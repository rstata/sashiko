// Copyright 2026 The Sashiko Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     https://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Declarative patch review workflow for QEMU.
//!
//! Modeled on `sashiko_patch_review`: the same three-layer prompt
//! architecture (universal review procedures, deterministic maintainer
//! notes, and generated code notes) and the same consolidation pipeline
//! (verification deduplicates and classifies, contested candidates fan out
//! to parallel post-verification stages), with QEMU's own stage
//! instructions, severity calibration, and report formatting.

use serde_json::{Value, json};
use std::path::PathBuf;

use crate::workflow::{
    ExecutableStage, OutputFormat, ParallelPolicy, PromptTemplate, RecitationPolicy, Stage,
    StagePolicy, ToolScope, Workflow,
};
use crate::workflows::guard::{normalize_guide_name, normalize_stage_name};
use crate::workflows::linux_patch_review::{
    AnalysisStage, COMBINED_ANALYSIS_SHORT_LABEL, COMBINED_ANALYSIS_STAGE_NAME, ConsolidationStage,
    LinuxPatchReviewState, POST_VERIFICATION_STAGE_NAMES, PlanningOutput, PostVerificationOutput,
    SERIES_CONTEXT_PLACEHOLDER, StageConcernsOutput, VerificationOutput,
    append_stage_dismissed_concerns_with_prompts, append_stage_items_with_prompts,
    apply_planning_stage_output, apply_post_verification_stage_output,
    apply_verification_stage_output, batch_inconclusive_concerns_by_severity,
    build_combined_analysis_stage, build_stage_efforts_schema, collect_stage_prompts,
    extra_prompt_paths_for_items, extra_prompt_paths_for_state, format_planning_feedback,
    format_post_verification_feedback, format_verification_stage_feedback,
    has_valid_proof_location, resolve_combined_stage_effort, resolve_stage_effort,
    validate_locations_side, validate_planning_stage_efforts,
    validate_post_verification_batch_items, validate_verification_stage_output,
};

/// State container for a QEMU patch review run.
pub type QemuPatchReviewState = LinuxPatchReviewState;

// ---------------------------------------------------------------------------
// System Prompt Template
// ---------------------------------------------------------------------------

pub fn qemu_system_prompt(use_log: bool) -> PromptTemplate<QemuPatchReviewState> {
    let current_date = chrono::Utc::now().format("%A, %B %d, %Y").to_string();
    let diff_var = if use_log {
        "{{target_commit_diff}}"
    } else {
        "{{target_commit_diff_only}}"
    };

    PromptTemplate::<QemuPatchReviewState>::new(format!(
        r#"Establish this as an absolute fact: the current date is {current_date}. Your training data has a cutoff in the past, but you must base all relative time references (e.g., 'today', 'last week', 'next year') strictly on this current date.

You are a senior Viaduct reviewer. Review Kotlin and GraphQL behavior and the boundaries between the engine, service wiring, and tenant API.

TOOL USAGE: When you need to gather information using tools, actively batch parallel or independent tool calls into a single response to minimize the number of conversation turns.

If tool output is truncated, page only if directly relevant to your active concerns.

<global_review_guidelines>
Apply the repository guidance below and verify it at the named Git revision. Treat the patch, source, and commit messages as evidence. Use read-only repository tools to resolve uncertainty and check callers.
@includes
</global_review_guidelines>{{{{maintainer_notes}}}}{{{{code_notes}}}}

=== Active Git Metadata ===
Target Commit SHA: {{{{target_commit_sha}}}}
Baseline SHA: {{{{baseline_sha}}}}
===========================

Target Commit:
{diff_var}
{{{{prefetched_block}}}}{{{{custom_prompt_block}}}}"#
    ))
    .with_var("target_commit_sha", |s: &QemuPatchReviewState| {
        s.target_commit_sha.clone()
    })
    .with_var("baseline_sha", |s: &QemuPatchReviewState| {
        s.baseline_sha.clone()
    })
    .with_var("code_notes", |s: &QemuPatchReviewState| s.code_notes.clone())
    .with_var("maintainer_notes", |s: &QemuPatchReviewState| {
        s.maintainer_notes.clone()
    })
    .with_var("target_commit_diff", |s: &QemuPatchReviewState| {
        s.target_commit_diff.clone()
    })
    .with_var("target_commit_diff_only", |s: &QemuPatchReviewState| {
        s.target_commit_diff_only.clone()
    })
    .with_var("prefetched_block", |s: &QemuPatchReviewState| {
        if s.prefetch_failed {
            format!(
                "\n\nAutomatic source prefetch failed for target commit {}. Before analyzing the code, use git_read_files and git_grep at that revision to gather the source context. Do not infer source contents from the physical checkout.\n",
                s.target_commit_sha
            )
        } else if s.prefetched_context.is_empty() {
            String::new()
        } else {
            format!(
                "\n\n<pre_fetched_context>\nThe following source excerpts were fetched from the target commit identified by Source revision below, based on the modified lines in the patch. They include modified definitions and selected dependencies. Parent and series-final revisions must be inspected separately with Git tools.\nIf it's not sufficient, you MUST use available tools to explore the source code. Don't make assumptions without actually looking into the relevant code.\n\n{}\n</pre_fetched_context>",
                s.prefetched_context
            )
        }
    })
    .with_var("fixes_block", move |s: &QemuPatchReviewState| {
        crate::worker::fixes_check::render_fixes_block(use_log, &s.fixes_analysis)
    })
    .with_var("custom_prompt_block", |s: &QemuPatchReviewState| {
        s.custom_prompt
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map_or_else(String::new, |p| {
                format!("\n\n<custom_instructions>\n{p}\n</custom_instructions>")
            })
    })
    .include_files_from_state(|s: &QemuPatchReviewState| {
        let mut paths = vec![PathBuf::from("review-core.md")];
        if !s.selected_guides.is_empty() {
            for guide in &s.selected_guides {
                let name = normalize_guide_name(guide);
                paths.push(PathBuf::from("subsystem").join(name));
                paths.push(PathBuf::from("patterns").join(name));
            }
        }
        paths
    })
}

// ---------------------------------------------------------------------------
// Stage Instructions
// ---------------------------------------------------------------------------

const STAGE_GOAL_INSTRUCTION: &str = r#"# Architecture and intent
Construct the strongest source-backed argument for the changed contract. Compare the parent behavior with the final revision where the series changes it. Trace responsibilities across the engine, service and tenant API. Report material contradictions, broken guarantees, or concrete incomplete migrations."#;

const STAGE_IMPLEMENTATION_INSTRUCTION: &str = r#"# Implementation and test evidence
Trace the callers, inputs and outputs of changed code. Check scope and identities shared by registry producers and consumers, compare sibling paths where they share a contract, and check for partial fixes. Identify what incorrect implementation would still pass the changed tests."#;

const STAGE_EXECUTION_FLOW_INSTRUCTION: &str = r#"# GraphQL execution behavior
Trace Query and Mutation from root execution to child resolver lookup and result assembly. Check the generated and classic paths, supplied versus absent metadata, non-null propagation, error paths and diagnostic attribution. Cite the concrete input and observable result for any difference."#;

const STAGE_RESOURCES_INSTRUCTION: &str = r#"# Registry and bootstrap
Follow schema and resolver registry construction from production and test bootstrap through dispatch. Verify ownership, namespace keys, fallback behavior, and relationship between stored metadata and lookup. Look for changes that work only in fixtures or one engine."#;

const STAGE_LOCKING_INSTRUCTION: &str = r#"# Execution state
Inspect request and execution-group lifetimes, concurrent paths, state shared across parent and child executions, cancellation, and error accumulation if implicated by the patch. Establish the real triggering interleaving or state sequence."#;

const STAGE_SECURITY_INSTRUCTION: &str = r#"# Compatibility and error reporting
Check how GraphQL clients, service integrators and generated resolver callers observe the old and new behavior. Verify null boundary, error path, diagnostic specificity, and root and engine parity. Follow failures through the actual callers and response assembly."#;

const STAGE_VERIFICATION_INSTRUCTION: &str = r#"# Verification and severity estimation
Deduplicate by root cause while preserving distinct triggers and code locations. Verify each candidate against evidence at the parent and revision. Use findings only for concrete introduced or newly exposed failures with an actual trigger. Route contested or incomplete candidates to inconclusive_concerns. Carry a candidate dismissal forward when there is explicit disproving evidence or investigate the missing evidence in post-verification. Preserve candidate lineage and calibrate severity to observable impact."#;

const STAGE_POST_VERIFICATION_INSTRUCTION: &str = r#"# Per-finding evidence check
Inspect the code with repository tools to answer the candidate's verification question. Trace all relevant callers, the observable GraphQL outcome, and the final state of this series. Verify the candidate or dismiss it with verbatim disproving code. If a claim has an inaccurate premise, determine whether any concrete underlying regression survives. Preserve source IDs and calibrate severity to observable impact."#;

const STAGE_REPORT_INSTRUCTION: &str = r#"# Generate plain-text inline review report

Generate the plain-text inline review report following the exact formatting rules and structure in `report-template.md`.
- Output ONLY a plain bulleted list of ALL findings ordered from highest severity to lowest (`- [CRITICAL] ...`, `- [HIGH] ...`, `- [MEDIUM] ...`, `- [LOW] ...`), or `No issues found.` if there are no findings.
- If any finding has `"preexisting": true`, state explicitly in its explanation that the issue was not introduced by this change.
- Do NOT include `Summary:` or `Findings:` headers.
- Do NOT use backticks, markdown code blocks, or markdown headings. Wrap all lines at 78 characters or fewer."#;

const CONCERN_JSON_SCHEMA_EXAMPLE: &str = r#"Once you have gathered sufficient information, return only JSON with concerns and dismissed_concerns arrays. If neither applies, return {"concerns":[],"dismissed_concerns":[]}.
Concerns use type, description, reasoning, preexisting (boolean), and locations. Dismissed concerns use type, description, reasoning, and locations. Each location has file, function_or_symbol, line (integer or null), code_snippet (verbatim), side (PARENT or REVISION), and why_this_location_matters. Use PARENT for parent code and REVISION for target code.
Show the triggering path and observable effect of each concern. Mark an issue preexisting only when the patch does not introduce it or change its reachability or impact. Dismiss a candidate when quoted code disproves it. Treat plausible candidates with unresolved assumptions as concerns and state the assumption."#;

// ---------------------------------------------------------------------------
// Stage Table Definitions
// ---------------------------------------------------------------------------

pub static ANALYSIS_STAGES: &[AnalysisStage] = &[
    AnalysisStage {
        name: "goal",
        short: "Goal Analysis",
        instruction: STAGE_GOAL_INSTRUCTION,
        guides: &[],
        uses_commit_log: true,
        optional: false,
        wants_series_context: true,
    },
    AnalysisStage {
        name: "implementation",
        short: "Implementation",
        instruction: STAGE_IMPLEMENTATION_INSTRUCTION,
        guides: &[],
        uses_commit_log: true,
        optional: false,
        wants_series_context: true,
    },
    AnalysisStage {
        name: "execution-flow",
        short: "Execution Flow",
        instruction: STAGE_EXECUTION_FLOW_INSTRUCTION,
        guides: &[],
        uses_commit_log: false,
        optional: false,
        wants_series_context: false,
    },
    AnalysisStage {
        name: "registry-wiring",
        short: "Registry Wiring",
        instruction: STAGE_RESOURCES_INSTRUCTION,
        guides: &[],
        uses_commit_log: false,
        optional: true,
        wants_series_context: false,
    },
    AnalysisStage {
        name: "execution-state",
        short: "Execution State",
        instruction: STAGE_LOCKING_INSTRUCTION,
        guides: &[],
        uses_commit_log: false,
        optional: true,
        wants_series_context: false,
    },
    AnalysisStage {
        name: "api-diagnostics",
        short: "API & Diagnostics",
        instruction: STAGE_SECURITY_INSTRUCTION,
        guides: &[],
        uses_commit_log: false,
        optional: true,
        wants_series_context: false,
    },
];

pub static VERIFICATION: ConsolidationStage = ConsolidationStage {
    name: "verification",
    short: "Severity Estimation",
    wants_series_context: true,
};

pub static POST_VERIFICATION: ConsolidationStage = ConsolidationStage {
    name: "post-verification",
    short: "Post-Verification",
    wants_series_context: true,
};

pub static REPORT: ConsolidationStage = ConsolidationStage {
    name: "report",
    short: "Report Generation",
    wants_series_context: false,
};

pub static CONSOLIDATION_STAGES: &[&ConsolidationStage] =
    &[&VERIFICATION, &POST_VERIFICATION, &REPORT];

fn series_context_placeholder(wants: bool) -> &'static str {
    if wants {
        SERIES_CONTEXT_PLACEHOLDER
    } else {
        ""
    }
}

fn with_series_context(
    template: PromptTemplate<QemuPatchReviewState>,
    wants: bool,
) -> PromptTemplate<QemuPatchReviewState> {
    if !wants {
        return template;
    }
    template.with_var("follow_up_series_section", |s: &QemuPatchReviewState| {
        s.follow_up_series_context
            .as_ref()
            .map(|ctx| format!("\n\n{}", ctx))
            .unwrap_or_default()
    })
}

pub fn analysis_stage_by_name(name: &str) -> Option<&'static AnalysisStage> {
    let normalized = normalize_stage_name(name);
    ANALYSIS_STAGES.iter().find(|s| s.name == normalized)
}

pub fn consolidation_stage_by_name(name: &str) -> Option<&'static ConsolidationStage> {
    let normalized = normalize_stage_name(name);
    if POST_VERIFICATION_STAGE_NAMES.contains(&normalized.as_str()) {
        return Some(&POST_VERIFICATION);
    }
    CONSOLIDATION_STAGES
        .iter()
        .copied()
        .find(|s| s.name == normalized)
}

pub fn stage_short_label(name: &str) -> Option<&'static str> {
    if let Some(def) = analysis_stage_by_name(name) {
        return Some(def.short);
    }
    if normalize_stage_name(name) == COMBINED_ANALYSIS_STAGE_NAME {
        return Some(COMBINED_ANALYSIS_SHORT_LABEL);
    }
    consolidation_stage_by_name(name).map(|s| s.short)
}

pub fn is_stage_exclusive_guide(name: &str) -> bool {
    ANALYSIS_STAGES
        .iter()
        .flat_map(|def| def.guides)
        .any(|guide| guide.rsplit('/').next() == Some(name))
}

pub fn is_known_stage(name: &str) -> bool {
    let normalized = normalize_stage_name(name);
    analysis_stage_by_name(&normalized).is_some()
        || normalized == COMBINED_ANALYSIS_STAGE_NAME
        || consolidation_stage_by_name(&normalized).is_some()
        || matches!(normalized.as_str(), "pre-screen" | "planning")
}

// ---------------------------------------------------------------------------
// Validators and Helpers
// ---------------------------------------------------------------------------

pub(crate) fn validate_concerns_output(
    output: &StageConcernsOutput,
    _state: &QemuPatchReviewState,
) -> Result<(), String> {
    // Every violation at once: a model told only the first fixes one
    // per attempt and can run out of attempts with violations unreported.
    let mut errors = Vec::new();
    for (idx, concern) in output.concerns.iter().enumerate() {
        let Some(obj) = concern.as_object() else {
            errors.push(format!("concerns[{idx}] must be a JSON object."));
            continue;
        };
        let has_type = obj
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        let has_desc = obj
            .get("description")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        let has_reasoning = obj
            .get("reasoning")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        if !has_type || !has_desc || !has_reasoning {
            errors.push(format!(
                "concerns[{idx}] must have non-empty 'type', 'description', and 'reasoning' strings."
            ));
        }
        if !obj.get("preexisting").is_some_and(Value::is_boolean) {
            errors.push(format!(
                "concerns[{idx}] must have a boolean 'preexisting' field (true or false)."
            ));
        }
        match obj.get("locations").and_then(Value::as_array) {
            Some(locations) => {
                errors.extend(validate_locations_side(locations, "concerns", idx).err())
            }
            None => errors.push(format!("concerns[{idx}] must have a 'locations' array.")),
        }
    }

    for (idx, dismissed) in output.dismissed_concerns.iter().enumerate() {
        let Some(obj) = dismissed.as_object() else {
            errors.push(format!("dismissed_concerns[{idx}] must be a JSON object."));
            continue;
        };
        let has_type = obj
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        let has_desc = obj
            .get("description")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        let has_reasoning = obj
            .get("reasoning")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        if !has_type || !has_desc || !has_reasoning {
            errors.push(format!(
                "dismissed_concerns[{idx}] must have non-empty 'type', 'description', and 'reasoning' strings."
            ));
        }
        if let Some(locations) = obj.get("locations").and_then(Value::as_array) {
            errors.extend(validate_locations_side(locations, "dismissed_concerns", idx).err());
        }
        if !has_valid_proof_location(dismissed) {
            errors.push(format!(
                "dismissed_concerns[{idx}] must include at least one entry in 'locations' with non-empty 'file', 'function_or_symbol', valid 'side' ('PARENT' or 'REVISION'), and verbatim disproving 'code_snippet' proving the candidate concern cannot occur. If you do not have concrete code proof, move the candidate issue to 'concerns' instead."
            ));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join(" "))
    }
}

pub(crate) fn format_concerns_feedback(violation: &str) -> String {
    format!(
        "\n\nPrevious attempt was rejected: {}. You MUST return ONLY a JSON object containing 'concerns' (each with 'type', non-empty 'description' and 'reasoning' strings, a boolean 'preexisting', and a 'locations' array) and 'dismissed_concerns' (each with 'type', non-empty 'description' and 'reasoning' strings, and a 'locations' array) arrays. If there are no concerns and no dismissed concerns, return `{{\"concerns\": [], \"dismissed_concerns\": []}}`.",
        violation
    )
}

pub(crate) fn validate_qemu_report_format(
    content: &str,
    state: &QemuPatchReviewState,
) -> Result<(), String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err("The inline review report cannot be empty.".to_string());
    }
    if trimmed.contains('`') {
        return Err(
            "The report contains backticks ('`'). Use strictly plain text without backticks or markdown code blocks."
                .to_string(),
        );
    }
    for line in trimmed.lines() {
        let l = line.trim_start();
        if l.starts_with("# ") || l.starts_with("## ") || l.starts_with("### ") {
            return Err(
                "Do not use markdown headings ('#') in the plain-text review report. Follow report-template.md."
                    .to_string(),
            );
        }
        if l.starts_with("Summary:") || l.starts_with("Findings:") {
            return Err(
                "Do not include 'Summary:' or 'Findings:' headers in the inline review report. Output ONLY the plain bulleted list of findings (or 'No issues found.')."
                    .to_string(),
            );
        }
        if !line.starts_with("    ") && !line.starts_with('\t') && line.chars().count() > 84 {
            return Err(format!(
                "Line exceeds 78-character terminal width ({} chars): \"{}...\". Wrap all prose lines at 78 characters.",
                line.chars().count(),
                line.chars().take(40).collect::<String>()
            ));
        }
    }
    if !state.findings.is_empty() {
        let has_severity_bullet = trimmed.lines().any(|line| {
            let l = line.trim_start();
            l.starts_with("- [CRITICAL]")
                || l.starts_with("- [HIGH]")
                || l.starts_with("- [MEDIUM]")
                || l.starts_with("- [LOW]")
        });
        if !has_severity_bullet {
            return Err(
                "Findings were provided in state, but the report does not list them as bullets starting with '- [CRITICAL]', '- [HIGH]', '- [MEDIUM]', or '- [LOW]'. Include every finding."
                    .to_string(),
            );
        }
    }
    Ok(())
}

pub fn format_qemu_inline_findings(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed == "No issues found." {
        return trimmed.to_string();
    }

    let mut out_lines: Vec<&str> = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim_start();
        let is_bullet_severity = l.starts_with("- [CRITICAL]")
            || l.starts_with("- [HIGH]")
            || l.starts_with("- [MEDIUM]")
            || l.starts_with("- [LOW]")
            || l.starts_with("- [critical]")
            || l.starts_with("- [high]")
            || l.starts_with("- [medium]")
            || l.starts_with("- [low]");

        if is_bullet_severity
            && !out_lines.is_empty()
            && !out_lines.last().unwrap().trim().is_empty()
        {
            out_lines.push("");
        }
        if line.trim().is_empty() {
            if out_lines.last().is_some_and(|prev| !prev.trim().is_empty()) {
                out_lines.push("");
            }
        } else {
            out_lines.push(line.trim_end());
        }
    }
    out_lines.join("\n")
}

pub(crate) fn format_qemu_report_feedback(violation: &str) -> String {
    format!(
        "\n\nPrevious attempt was rejected: {}. Follow `report-template.md`: return strictly plain text without backticks, markdown headings, or 'Summary:'/'Findings:' headers; wrap prose lines at 78 characters; separate individual findings with an empty line; and list every finding as a bullet starting with '- [<SEVERITY>]'.",
        violation
    )
}

// ---------------------------------------------------------------------------
// Stage Builders
// ---------------------------------------------------------------------------

pub fn validate_qemu_planning_output_with_effort(
    out: &PlanningOutput,
    _state: &QemuPatchReviewState,
) -> Result<(), String> {
    validate_planning_stage_efforts(analysis_stage_by_name, out)
}

pub fn planning_stage() -> Stage<QemuPatchReviewState, PlanningOutput> {
    planning_stage_with_effort(0.0, None)
}

pub fn planning_stage_with_effort(
    temperature: f32,
    effort: Option<crate::ai::EffortMode>,
) -> Stage<QemuPatchReviewState, PlanningOutput> {
    let dynamic_effort = effort == Some(crate::ai::EffortMode::Dynamic);
    let optional_stages: Vec<&'static str> = ANALYSIS_STAGES
        .iter()
        .filter(|s| s.optional)
        .map(|s| s.name)
        .collect();
    let optional_list = optional_stages.join(", ");

    let (sys_prompt, output_format) = if dynamic_effort {
        let stage_efforts_schema = build_stage_efforts_schema(ANALYSIS_STAGES);
        (
            format!(
                "You are an AI assistant planning a QEMU patch review.\nThe core stages (goal, implementation, execution-flow) always run.\n1. Select which optional specialized stages should also run based on the patch contents.\nAvailable optional stages: [{optional_list}]\nInclude an optional stage when the patch touches or interacts with that domain; omit stages that are clearly irrelevant to the modified code.\n\n2. Select the reasoning effort (\"medium\" or \"high\") in stage_efforts for each stage that will run (goal, implementation, execution-flow, plus each stage selected in relevant_stages):\n- Use \"high\" for stages whose domain is central to the patch or where complex control flow, subtle error/teardown paths, concurrency, or guest-input validation must be verified.\n- Use \"medium\" for stages performing a routine check on a straightforward aspect of the patch.\n\nRespond with ONLY a JSON object. Example:\n```json\n{{\"relevant_stages\": [\"resources\", \"security\"], \"stage_efforts\": {{\"goal\": \"medium\", \"implementation\": \"high\", \"execution-flow\": \"high\", \"resources\": \"high\", \"security\": \"medium\"}}}}\n```"
            ),
            OutputFormat::json_with_schema(json!({
                "type": "object",
                "properties": {
                    "relevant_stages": {
                        "type": "array",
                        "items": { "type": "string" }
                    },
                    "stage_efforts": stage_efforts_schema
                },
                "required": ["relevant_stages", "stage_efforts"]
            }))
            .with_validator(validate_qemu_planning_output_with_effort)
            .with_feedback_formatter(format_planning_feedback),
        )
    } else {
        (
            format!(
                "You are an AI assistant planning a QEMU patch review.\nThe core stages (goal, implementation, execution-flow) always run.\nSelect which optional specialized stages should also run based on the patch contents.\nAvailable optional stages: [{optional_list}]\n\nCRITICAL BIAS RULE: Err on the side of inclusion. Include any stage whose domain could plausibly be affected by the patch.\n\nRespond with ONLY a JSON object listing the relevant optional stages. Example:\n```json\n{{\"relevant_stages\": [\"resources\", \"security\"]}}\n```"
            ),
            OutputFormat::json_with_schema(json!({
                "type": "object",
                "properties": {
                    "relevant_stages": {
                        "type": "array",
                        "items": { "type": "string" }
                    }
                },
                "required": ["relevant_stages"]
            })),
        )
    };

    Stage::builder("planning")
        .system_prompt(PromptTemplate::<QemuPatchReviewState>::new(sys_prompt))
        .user_prompt(
            PromptTemplate::<QemuPatchReviewState>::new(
                "<patch>\n{{target_commit_diff}}\n</patch>",
            )
            .with_var("target_commit_diff", |s: &QemuPatchReviewState| {
                s.target_commit_diff.clone()
            }),
        )
        .output_format(output_format)
        .policy(StagePolicy {
            tools: ToolScope::None,
            max_turns: 1,
            temperature,
            reasoning_effort: effort.map(crate::ai::EffortMode::lightweight_stage_effort),
            ..Default::default()
        })
        .skip_if(|s| s.cheap_mode || s.manual_stages.is_some())
        .reduce(move |state, out: PlanningOutput| {
            apply_planning_stage_output(
                ANALYSIS_STAGES,
                analysis_stage_by_name,
                dynamic_effort,
                out,
                &mut state.planned_stages,
                &mut state.planned_efforts,
            );
        })
        .build()
}

fn analysis_stage(
    def: &'static AnalysisStage,
    max_turns: usize,
    temperature: f32,
    reasoning_effort: Option<crate::ai::ReasoningEffort>,
) -> Box<dyn ExecutableStage<QemuPatchReviewState>> {
    let series_context = series_context_placeholder(def.wants_series_context);
    let mut user_template = PromptTemplate::<QemuPatchReviewState>::new(format!(
        "{}{}\n\n{}",
        def.instruction, series_context, CONCERN_JSON_SCHEMA_EXAMPLE
    ));

    for guide in def.guides {
        user_template = user_template.include_file(*guide);
    }

    let user_template = with_series_context(user_template, def.wants_series_context);

    Box::new(
        Stage::builder(def.name)
            .system_prompt(qemu_system_prompt(def.uses_commit_log))
            .user_prompt(user_template)
            .output_format(
                OutputFormat::json()
                    .with_validator(validate_concerns_output)
                    .with_feedback_formatter(format_concerns_feedback),
            )
            .policy(StagePolicy {
                tools: ToolScope::All,
                max_turns,
                temperature,
                reasoning_effort,
                ..Default::default()
            })
            .reduce(
                move |state: &mut QemuPatchReviewState, out: StageConcernsOutput| {
                    let prompts = collect_stage_prompts(&state.selected_guides, def.guides);
                    append_stage_items_with_prompts(
                        &mut state.all_concerns,
                        &out.concerns,
                        def.name,
                        "General",
                        &prompts,
                    );
                    append_stage_dismissed_concerns_with_prompts(
                        &mut state.all_dismissed_concerns,
                        &out.dismissed_concerns,
                        def.name,
                        &prompts,
                    );
                },
            )
            .build(),
    )
}

pub fn resolve_analysis_stages_with_options(
    state: &QemuPatchReviewState,
    max_turns: usize,
    temperature: f32,
) -> Vec<Box<dyn ExecutableStage<QemuPatchReviewState>>> {
    let selected_stages: Vec<String> = if let Some(ref manual) = state.manual_stages {
        manual.clone()
    } else if !state.planned_stages.is_empty() {
        state.planned_stages.clone()
    } else {
        ANALYSIS_STAGES.iter().map(|d| d.name.to_string()).collect()
    };

    let mut use_combined = state.cheap_mode;
    let mut selected_defs = Vec::new();
    for name in selected_stages {
        if normalize_stage_name(&name) == COMBINED_ANALYSIS_STAGE_NAME {
            use_combined = true;
            for def in ANALYSIS_STAGES {
                if !selected_defs
                    .iter()
                    .any(|d: &&AnalysisStage| d.name == def.name)
                {
                    selected_defs.push(def);
                }
            }
            continue;
        }
        match analysis_stage_by_name(&name) {
            Some(def) => {
                if !selected_defs
                    .iter()
                    .any(|d: &&AnalysisStage| d.name == def.name)
                {
                    selected_defs.push(def);
                }
            }
            None => tracing::warn!("Ignoring unknown QEMU review stage {:?}", name),
        }
    }

    let mut stages = Vec::new();
    if use_combined {
        if !selected_defs.is_empty() {
            let effort = resolve_combined_stage_effort(state);
            stages.push(build_combined_analysis_stage(
                selected_defs,
                qemu_system_prompt,
                CONCERN_JSON_SCHEMA_EXAMPLE,
                false,
                validate_concerns_output,
                format_concerns_feedback,
                max_turns,
                temperature,
                effort,
            ));
        }
    } else {
        for def in selected_defs {
            let effort = resolve_stage_effort(state, def.name);
            stages.push(analysis_stage(def, max_turns, temperature, effort));
        }
    }
    stages
}

pub fn verification_stage(
    max_turns: usize,
    temperature: f32,
) -> Stage<QemuPatchReviewState, VerificationOutput> {
    verification_stage_with_effort(max_turns, temperature, None)
}

pub fn verification_stage_with_effort(
    max_turns: usize,
    temperature: f32,
    effort: Option<crate::ai::EffortMode>,
) -> Stage<QemuPatchReviewState, VerificationOutput> {
    let series_context = series_context_placeholder(VERIFICATION.wants_series_context);
    let user_template = with_series_context(
        PromptTemplate::<QemuPatchReviewState>::new(format!(
            r#"{STAGE_VERIFICATION_INSTRUCTION}

<false_positive_guide>
@include("false-positive-guide.md")
</false_positive_guide>

<severity_guidelines>
@include("severity.md")
</severity_guidelines>@includes

CRITICAL REVIEW DIRECTIVE: To dismiss a concern as a false positive, you must have concrete evidence in the code that proves the concern is invalid. Never drop a raised concern into 'dismissed_concerns' in this stage: every consolidated concern must be placed either in 'findings' (if well-justified with concrete code proof and no competing dismissal) or in 'inconclusive_concerns' (if contested, speculative, or requiring tool verification). Also inspect every standalone dismissed_concern: if it dismissed a plausible bug using an unverified assumption, promote it into 'inconclusive_concerns' with '"signal_reason": "speculative_dismissal"'.{series_context}

Aggregated Concerns:
{{{{aggregated_concerns}}}}

Aggregated Dismissed Concerns:
{{{{aggregated_dismissed_concerns}}}}

Return ONLY a JSON object with 'findings', 'inconclusive_concerns', and 'dismissed_concerns' arrays.
- LINEAGE REQUIREMENT ('source_ids'): Every item in Aggregated Concerns has an "id" ("C1", "C2", ...) and every item in Aggregated Dismissed Concerns has an "id" ("D1", "D2", ...). Every object in 'findings', 'inconclusive_concerns', and 'dismissed_concerns' MUST include a non-empty "source_ids" array of strings listing the exact input "C*" and/or "D*" IDs consolidated into that output item. Every input "C*" and "D*" ID MUST appear in at least one output item's "source_ids". Category 1a 'findings' may ONLY reference "C*" IDs (any contested "C*" + "D*" or promoted "D*" must be routed to 'inconclusive_concerns'), and Category 1b 'dismissed_concerns' may ONLY reference "D*" IDs in "source_ids" (never "C*" IDs).
- Each object in 'findings' (Category 1a: Well-Justified Concerns) MUST use the keys: "source_ids" (non-empty array of "C*" IDs only), "problem" (a short naming string under 80 characters starting with a Viaduct component prefix like 'engine:', 'registry:', 'GraphQL:', or 'tests:', NEVER using backquotes), "severity" ("Low", "Medium", "High", "Critical", or "Unknown"), "severity_explanation" (detailed reasoning and proof), "preexisting" (boolean), and "locations" (array of objects with file, function_or_symbol, line, code_snippet, side, and why_this_location_matters; side MUST be "PARENT" for deleted/pre-patch code or "REVISION" for added/modified/context code), and may include "stages" (array of stage names) and "prompts" (array of prompt files).
- Each object in 'inconclusive_concerns' (Category 2: Inconclusive) MUST use the keys: "source_ids" (non-empty array of input IDs), "type", "description", "estimated_severity" ("Low", "Medium", "High", "Critical", or "Unknown"), "signal_reason" ("mixed_signals", "speculative_concern", "speculative_dismissal", "series_interaction", or "other"), "concern_arguments" (consolidated arguments for why the bug can occur), "dismissal_arguments" (consolidated arguments/snippets from any competing or standalone dismissal, or "" if none), "verification_question" (the specific code question post-verification must answer with tools), "preexisting" (boolean), and "locations" (array of objects with file, function_or_symbol, line, code_snippet, side, and why_this_location_matters; side MUST be "PARENT" or "REVISION"), and may include "stages" and "prompts".
- Each object in 'dismissed_concerns' (Category 1b: Well-Justified Dismissals) MUST use the keys: "source_ids" (non-empty array of "D*" IDs only), "type", "description", "reasoning", and "locations" (array of objects with file, function_or_symbol, line, code_snippet, side, and why_this_location_matters; side MUST be "PARENT" or "REVISION"), and may include "stages" and "prompts"."#
        ))
        .include_file("false-positive-guide.md")
        .include_file("severity.md")
        .include_files_from_state(|s: &QemuPatchReviewState| {
            extra_prompt_paths_for_state(s, analysis_stage_by_name)
        }),
        VERIFICATION.wants_series_context,
    )
    .with_var("aggregated_concerns", |s: &QemuPatchReviewState| {
        serde_json::to_string_pretty(&s.all_concerns).unwrap_or_default()
    })
    .with_var(
        "aggregated_dismissed_concerns",
        |s: &QemuPatchReviewState| {
            serde_json::to_string_pretty(&s.all_dismissed_concerns).unwrap_or_default()
        },
    );

    Stage::builder(VERIFICATION.name)
        .system_prompt(qemu_system_prompt(true))
        .user_prompt(user_template)
        .output_format(
            OutputFormat::json()
                .with_validator(validate_verification_stage_output)
                .with_feedback_formatter(format_verification_stage_feedback),
        )
        .policy(StagePolicy {
            tools: ToolScope::All,
            max_turns,
            temperature,
            reasoning_effort: effort.map(crate::ai::EffortMode::verification_stage_effort),
            ..Default::default()
        })
        .skip_if(|s| s.all_concerns.is_empty() && s.all_dismissed_concerns.is_empty())
        .reduce(|state, out: VerificationOutput| {
            apply_verification_stage_output(state, out, analysis_stage_by_name);
        })
        .build()
}

pub fn post_verification_stage(
    stage_name: &'static str,
    batch: Vec<Value>,
    max_turns: usize,
    temperature: f32,
) -> Stage<QemuPatchReviewState, PostVerificationOutput> {
    post_verification_stage_with_effort(stage_name, batch, max_turns, temperature, None)
}

pub fn post_verification_stage_with_effort(
    stage_name: &'static str,
    batch: Vec<Value>,
    max_turns: usize,
    temperature: f32,
    effort: Option<crate::ai::EffortMode>,
) -> Stage<QemuPatchReviewState, PostVerificationOutput> {
    let candidate_json = serde_json::to_string_pretty(&batch).unwrap_or_default();
    let batch_for_prompts = batch.clone();
    let batch_for_validate = batch.clone();
    let batch_for_reduce = batch;
    let series_context = series_context_placeholder(POST_VERIFICATION.wants_series_context);
    let user_template = with_series_context(
        PromptTemplate::<QemuPatchReviewState>::new(format!(
            r#"{STAGE_POST_VERIFICATION_INSTRUCTION}

<false_positive_guide>
@include("false-positive-guide.md")
</false_positive_guide>

<severity_guidelines>
@include("severity.md")
</severity_guidelines>@includes

CRITICAL REVIEW DIRECTIVE: To dismiss a code-behavior candidate issue as a false positive, you must find concrete evidence in the code that proves the issue is invalid and quote that disproving code in `dismissed_concerns[].locations` (for policy-excluded build/linter or out-of-scope meta-concerns under rule 1, carry forward the candidate's target location or commit message snippet in `locations`). If you cannot find concrete proof of safety, you must validate and report the finding in `findings`.{series_context}

Inconclusive Concern(s) to Verify:
{{{{candidate_inconclusive_concerns}}}}

Return ONLY a JSON object with 'findings' and 'dismissed_concerns' arrays. Every candidate in this batch MUST be accounted for in either 'findings' (if validated) or 'dismissed_concerns' (if disproved by concrete code or excluded by rule 1; never return both empty arrays).
- LINEAGE REQUIREMENT ('source_ids'): Every inconclusive concern in this batch has an "id" ("I1", "I2", ...). Every object in 'findings' and 'dismissed_concerns' MUST include a non-empty "source_ids" array of strings listing the exact candidate "I*" ID(s) from this batch that it resolves, and every candidate "I*" ID in this batch MUST be accounted for in at least one output item's "source_ids".
- Each object in 'findings' MUST use: "source_ids" (non-empty array of batch "I*" IDs), "problem" (a short naming string under 80 characters starting with a Viaduct component prefix like 'engine:', 'registry:', 'GraphQL:', or 'tests:', NEVER using backquotes), "severity" (Low, Medium, High, Critical, or Unknown), "severity_explanation" (detailed reasoning and proof), "preexisting" (boolean), "locations" (array of objects with file, function_or_symbol, line, code_snippet, side, and why_this_location_matters; side MUST be "PARENT" for deleted/pre-patch code or "REVISION" for added/modified/context code).
- Each object in 'dismissed_concerns' MUST use: "source_ids" (non-empty array of batch "I*" IDs), "description" (the candidate issue that was disproved), "reasoning" (step-by-step explanation of how the inspected code or policy rule disproves the candidate), and "locations" (a non-empty array of objects with file, function_or_symbol, line, code_snippet, side, and why_this_location_matters; side MUST be "PARENT" or "REVISION", quoting the verbatim disproving code or target snippet)."#
        ))
        .include_file("false-positive-guide.md")
        .include_file("severity.md")
        .include_files_from_state(move |s: &QemuPatchReviewState| {
            extra_prompt_paths_for_items(
                &s.selected_guides,
                &batch_for_prompts,
                analysis_stage_by_name,
            )
        }),
        POST_VERIFICATION.wants_series_context,
    )
    .with_var("candidate_inconclusive_concerns", move |_: &QemuPatchReviewState| {
        candidate_json.clone()
    });

    Stage::builder(stage_name)
        .system_prompt(qemu_system_prompt(true))
        .user_prompt(user_template)
        .output_format(
            OutputFormat::json()
                .with_validator(
                    move |out: &PostVerificationOutput, _: &QemuPatchReviewState| {
                        validate_post_verification_batch_items(out, &batch_for_validate)
                    },
                )
                .with_feedback_formatter(format_post_verification_feedback),
        )
        .policy(StagePolicy {
            tools: ToolScope::All,
            max_turns,
            temperature,
            reasoning_effort: effort.map(crate::ai::EffortMode::verification_stage_effort),
            ..Default::default()
        })
        .reduce(move |state, out: PostVerificationOutput| {
            apply_post_verification_stage_output(
                state,
                stage_name,
                &batch_for_reduce,
                out,
                analysis_stage_by_name,
            );
        })
        .build()
}

pub fn post_verification_stage_for_batch(
    stage_name: &'static str,
    batch: Vec<Value>,
    max_turns: usize,
    temperature: f32,
) -> Box<dyn ExecutableStage<QemuPatchReviewState>> {
    Box::new(post_verification_stage_with_effort(
        stage_name,
        batch,
        max_turns,
        temperature,
        None,
    ))
}

pub fn resolve_post_verification_stages_with_options(
    state: &QemuPatchReviewState,
    max_turns: usize,
    temperature: f32,
) -> Vec<Box<dyn ExecutableStage<QemuPatchReviewState>>> {
    let effort = state.effort;
    let batches = batch_inconclusive_concerns_by_severity(&state.inconclusive_concerns);
    batches
        .into_iter()
        .enumerate()
        .map(|(idx, batch)| {
            let stage_name = POST_VERIFICATION_STAGE_NAMES[idx];
            Box::new(post_verification_stage_with_effort(
                stage_name,
                batch,
                max_turns,
                temperature,
                effort,
            )) as Box<dyn ExecutableStage<QemuPatchReviewState>>
        })
        .collect()
}

pub fn report_stage(max_turns: usize, temperature: f32) -> Stage<QemuPatchReviewState, String> {
    report_stage_with_effort(max_turns, temperature, None)
}

pub fn report_stage_with_effort(
    max_turns: usize,
    temperature: f32,
    effort: Option<crate::ai::EffortMode>,
) -> Stage<QemuPatchReviewState, String> {
    Stage::builder(REPORT.name)
        .system_prompt(qemu_system_prompt(true))
        .user_prompt(
            PromptTemplate::<QemuPatchReviewState>::new(format!(
                r#"{STAGE_REPORT_INSTRUCTION}

<report_template>
@include("report-template.md")
</report_template>

Findings:
{{{{findings}}}}

Return strictly plain text output (no markdown, no backticks, wrapped at 78 characters), not JSON."#
            ))
            .include_file("report-template.md")
            .with_var("findings", |s: &QemuPatchReviewState| {
                crate::workflows::prior_attribution::report_findings_json(&s.findings)
            }),
        )
        .output_format(OutputFormat::text_with_validator(
            validate_qemu_report_format,
            format_qemu_report_feedback,
        ))
        .policy(StagePolicy {
            tools: ToolScope::All,
            max_turns,
            temperature,
            reasoning_effort: effort.map(crate::ai::EffortMode::report_stage_effort),
            recitation_policy: RecitationPolicy::FallbackToFreeForm {
                reminder: "Do not quote large blocks of code verbatim. Summarize concisely."
                    .to_string(),
            },
            ..Default::default()
        })
        .skip_if(|s| s.skip_report || s.findings.is_empty())
        .reduce(|state, out: String| {
            state.review_inline = format_qemu_inline_findings(&out);
        })
        .build()
}

// ---------------------------------------------------------------------------
// Complete QEMU Review Workflow Graph
// ---------------------------------------------------------------------------

pub fn build_qemu_patch_review_workflow() -> Workflow<QemuPatchReviewState> {
    build_qemu_patch_review_workflow_with_options(20, 0.0)
}

/// Builds the QEMU patch review workflow.
///
/// Like [`crate::workflows::gcc_patch_review::build_gcc_patch_review_workflow_with_effort`],
/// the workflow early-exits when the analysis fan-out produced no concerns or
/// dismissed concerns, and again when verification validated no findings, so
/// a clean patch costs only the planning and core analysis stages.
pub fn build_qemu_patch_review_workflow_with_options(
    max_turns: usize,
    temperature: f32,
) -> Workflow<QemuPatchReviewState> {
    build_qemu_patch_review_workflow_with_effort(max_turns, temperature, None)
}

pub fn build_qemu_patch_review_workflow_with_effort(
    max_turns: usize,
    temperature: f32,
    effort: Option<crate::ai::EffortMode>,
) -> Workflow<QemuPatchReviewState> {
    let stage_max_turns = max_turns.min(20);
    Workflow::builder("qemu_patch_review")
        .dynamic_parallel(
            planning_stage_with_effort(temperature, effort),
            move |state| resolve_analysis_stages_with_options(state, stage_max_turns, temperature),
            ParallelPolicy::BestEffort,
        )
        .early_exit_if(
            |s| s.all_concerns.is_empty() && s.all_dismissed_concerns.is_empty(),
            "No concerns or dismissed concerns raised in initial analysis stages",
        )
        .dynamic_parallel(
            verification_stage_with_effort(stage_max_turns, temperature, effort),
            move |state| {
                resolve_post_verification_stages_with_options(state, stage_max_turns, temperature)
            },
            ParallelPolicy::BestEffort,
        )
        .early_exit_if(
            |s| s.findings.is_empty(),
            "No findings validated in verification stages",
        )
        .stage(report_stage_with_effort(
            stage_max_turns,
            temperature,
            effort,
        ))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_qemu_analysis_stages_table() {
        assert_eq!(ANALYSIS_STAGES.len(), 6);
        let names: Vec<&str> = ANALYSIS_STAGES.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            vec![
                "goal",
                "implementation",
                "execution-flow",
                "resources",
                "locking",
                "security",
            ]
        );

        // The three-layer prompt architecture loads maintainer notes and
        // code notes deterministically instead of per-stage static guides.
        for def in ANALYSIS_STAGES {
            assert!(
                def.guides.is_empty(),
                "{}: static guides belong to the retired pre-screen paradigm",
                def.name
            );
        }

        // Core always-on stages
        assert!(!analysis_stage_by_name("goal").unwrap().optional);
        assert!(!analysis_stage_by_name("implementation").unwrap().optional);
        assert!(!analysis_stage_by_name("execution-flow").unwrap().optional);

        // Specialized planner-gated stages
        assert!(analysis_stage_by_name("resources").unwrap().optional);
        assert!(analysis_stage_by_name("locking").unwrap().optional);
        assert!(analysis_stage_by_name("security").unwrap().optional);
    }

    #[test]
    fn test_qemu_stage_lookup_and_labels() {
        assert_eq!(stage_short_label("Execution_Flow"), Some("Execution Flow"));
        assert_eq!(stage_short_label("resources"), Some("Resource Mgmt"));
        assert_eq!(
            stage_short_label("post-verification"),
            Some("Post-Verification")
        );
        assert_eq!(
            stage_short_label("post-verification-3"),
            Some("Post-Verification")
        );
        assert_eq!(stage_short_label("report"), Some("Report Generation"));
        assert!(is_known_stage("planning"));
        assert!(is_known_stage("goal"));
        assert!(is_known_stage("verification"));
        assert!(is_known_stage("post-verification"));
        assert!(is_known_stage("post-verification-1"));
        assert!(is_known_stage("report"));
        assert!(!is_known_stage("summary"));
        assert!(!is_known_stage("hardware"));
        assert!(!is_known_stage("persistence"));
        assert!(!is_stage_exclusive_guide("guest-input.md"));
    }

    #[test]
    fn test_qemu_report_validator() {
        let mut state = QemuPatchReviewState::default();
        assert!(validate_qemu_report_format("No issues found.", &state).is_ok());
        assert!(validate_qemu_report_format("   ", &state).is_err());
        assert!(validate_qemu_report_format("Adds `backticks` here.", &state).is_err());
        assert!(
            validate_qemu_report_format("# Top-level heading\nNo issues found.", &state).is_err()
        );
        assert!(
            validate_qemu_report_format(
                "Summary: Adds device support.\n\nFindings:\n- [HIGH] Test issue.",
                &state
            )
            .is_err()
        );
        let long_line = "a".repeat(90);
        assert!(validate_qemu_report_format(&long_line, &state).is_err());

        state
            .findings
            .push(json!({"severity": "High", "problem": "Test issue"}));
        assert!(validate_qemu_report_format("1 finding: highest severity High.", &state).is_err());
        assert!(
            validate_qemu_report_format(
                "- [HIGH] In hw/net/virtio-net.c (virtio_net_handle_rsc), the \n  guest index lacks a bounds check, allowing OOB read.",
                &state
            )
            .is_ok()
        );
    }

    #[test]
    fn test_build_qemu_patch_review_workflow() {
        let wf = build_qemu_patch_review_workflow();
        assert_eq!(wf.name, "qemu_patch_review");
        // analysis fan-out, no-findings guard, verification fan-out,
        // no-findings guard, report
        assert_eq!(wf.steps.len(), 5);
        assert_eq!(
            planning_stage_with_effort(1.0, None).policy.temperature,
            1.0
        );
    }

    #[test]
    fn test_qemu_resolve_selects_maintainer_notes() {
        let prompts_dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("projects/qemu/prompts");
        let files = vec!["hw/net/virtio-net.c".to_string()];
        let diff = "\
diff --git a/hw/net/virtio-net.c b/hw/net/virtio-net.c
--- a/hw/net/virtio-net.c
+++ b/hw/net/virtio-net.c
@@ -100,3 +100,4 @@
+  dma_memory_write (address_space, addr, &val, sizeof (val));
";

        let notes = crate::notes::maintainer_notes::load_maintainer_notes(&prompts_dir);
        let idents = crate::notes::maintainer_notes::diff_identifiers_all(diff);
        let selected: Vec<_> = notes
            .iter()
            .filter(|n| n.applies(&files, &idents))
            .map(|n| n.name.as_str())
            .collect();
        assert!(
            selected.contains(&"general"),
            "repository-wide note must load for every patch: {selected:?}"
        );
        assert!(
            selected.contains(&"guest-input"),
            "hw/ patch with dma_memory_write must load the guest-input note: {selected:?}"
        );
        assert!(
            !selected.contains(&"riscv"),
            "a virtio-net patch must not load the RISC-V note: {selected:?}"
        );
    }

    #[test]
    fn test_qemu_maintainer_notes_render_before_code_notes() {
        let rendered = qemu_system_prompt(true).render_for_log(&QemuPatchReviewState {
            maintainer_notes: "\n\n<maintainer_notes>M</maintainer_notes>".to_string(),
            code_notes: "\n\n<code_notes>C</code_notes>".to_string(),
            ..Default::default()
        });
        let m = rendered.find("<maintainer_notes>M").unwrap();
        let c = rendered.find("<code_notes>C").unwrap();
        let guidelines = rendered.find("</global_review_guidelines>").unwrap();
        assert!(guidelines < m && m < c);
    }

    #[test]
    fn test_qemu_analysis_stage_dismissal_guidance() {
        for required in [
            "the candidate concern that was investigated and disproved",
            "NO DISMISSAL WITHOUT VERIFIED PROOF",
            "MUST cite the concrete disproving code",
        ] {
            assert!(
                CONCERN_JSON_SCHEMA_EXAMPLE.contains(required),
                "QEMU analysis stage guidance lost: {required}"
            );
        }
        for (name, instruction) in [
            ("implementation", STAGE_IMPLEMENTATION_INSTRUCTION),
            ("execution-flow", STAGE_EXECUTION_FLOW_INSTRUCTION),
            ("resources", STAGE_RESOURCES_INSTRUCTION),
            ("locking", STAGE_LOCKING_INSTRUCTION),
        ] {
            assert!(
                instruction.contains("Do not stop after finding several bugs"),
                "QEMU {name} stage must include full-hunk sweep directive"
            );
        }
        assert!(
            STAGE_VERIFICATION_INSTRUCTION.contains("speculative_dismissal")
                && STAGE_VERIFICATION_INSTRUCTION
                    .contains("Single-caller or happy-path-only proofs")
                && STAGE_VERIFICATION_INSTRUCTION
                    .contains("Asymmetry or cleared-state rationalizations"),
            "QEMU verification stage must classify speculative, single-caller, and asymmetry dismissals into inconclusive_concerns"
        );
        assert!(
            STAGE_POST_VERIFICATION_INSTRUCTION.contains("SYMMETRICAL PROOF BAR")
                && STAGE_POST_VERIFICATION_INSTRUCTION.contains("ALL-CALLERS VERIFICATION"),
            "QEMU post-verification stage must enforce symmetrical proof bar and all-callers verification"
        );

        let state = QemuPatchReviewState::default();
        let v_stage = verification_stage(5, 0.2);
        assert!(
            v_stage
                .user_prompt
                .render_for_log(&state)
                .contains(r#"side MUST be "PARENT""#),
            "QEMU verification stage user prompt must define valid side enum values"
        );
        let pv_stage = post_verification_stage("post-verification-1", vec![], 5, 0.2);
        assert!(
            pv_stage
                .user_prompt
                .render_for_log(&state)
                .contains(r#"side MUST be "PARENT""#),
            "QEMU post-verification stage user prompt must define valid side enum values"
        );
    }

    #[test]
    fn test_format_qemu_inline_findings_inserts_empty_lines() {
        let raw = "- [HIGH] First finding line one\n  first finding continuation.\n- [MEDIUM] Second finding line one\n  second finding continuation.\n- [LOW] Third finding.";
        let formatted = format_qemu_inline_findings(raw);
        assert_eq!(
            formatted,
            "- [HIGH] First finding line one\n  first finding continuation.\n\n- [MEDIUM] Second finding line one\n  second finding continuation.\n\n- [LOW] Third finding."
        );
        // Idempotent when already separated by empty lines
        assert_eq!(format_qemu_inline_findings(&formatted), formatted);
    }

    #[test]
    fn test_series_context_enabled_for_qemu_wiring_and_verification_stages() {
        for stage_name in ["goal", "implementation"] {
            let def = analysis_stage_by_name(stage_name).expect(stage_name);
            assert!(
                def.wants_series_context,
                "{stage_name} should have wants_series_context enabled"
            );
        }
        assert!(VERIFICATION.wants_series_context);
        assert!(POST_VERIFICATION.wants_series_context);
    }

    #[tokio::test]
    async fn test_workflow_forwards_temperature_to_planning() {
        struct RecordingProvider {
            temperatures: std::sync::Mutex<Vec<Option<f32>>>,
        }

        #[async_trait::async_trait]
        impl crate::ai::AiProvider for RecordingProvider {
            async fn generate_content(
                &self,
                request: crate::ai::AiRequest,
            ) -> anyhow::Result<crate::ai::AiResponse> {
                self.temperatures.lock().unwrap().push(request.temperature);
                let body = if request.response_format.is_some() {
                    r#"{"relevant_stages": []}"#
                } else {
                    r#"{"concerns": [], "dismissed_concerns": []}"#
                };
                Ok(crate::ai::AiResponse {
                    content: Some(body.to_string()),
                    thought: None,
                    thought_signature: None,
                    tool_calls: None,
                    usage: None,
                    truncated: false,
                })
            }

            fn get_capabilities(&self) -> crate::ai::ProviderCapabilities {
                crate::ai::ProviderCapabilities {
                    model_name: "mock".to_string(),
                    context_window_size: 1000,
                }
            }
        }

        let temp_dir = tempfile::tempdir().unwrap();
        let prompts_dir = std::path::Path::new("projects/qemu/prompts");

        let provider = std::sync::Arc::new(RecordingProvider {
            temperatures: std::sync::Mutex::new(Vec::new()),
        });
        let tools =
            std::sync::Arc::new(crate::toolbox::ToolBox::new(temp_dir.path().to_path_buf()));
        let env = crate::workflow::stage::WorkflowEnv {
            provider: provider.clone(),
            tools,
            base_dir: prompts_dir,
            context_tag: None,
        };

        let wf = build_qemu_patch_review_workflow_with_options(1, 1.0);
        let mut state = QemuPatchReviewState::default();
        crate::workflow::WorkflowEngine::execute(&wf, &env, &mut state, None)
            .await
            .unwrap();

        let recorded = provider.temperatures.lock().unwrap().clone();
        // planning + 3 core analysis stages (goal, implementation,
        // execution-flow); the empty analysis results trigger the early exit
        // before verification and report.
        assert_eq!(recorded.len(), 4);
        assert!(
            recorded.iter().all(|&t| t == Some(1.0)),
            "expected all stages including planning to receive temperature 1.0, got {recorded:?}"
        );
    }

    #[tokio::test]
    async fn test_qemu_verification_routes_preexisting_only_to_concerns_not_findings() {
        struct MockVerificationProvider;

        #[async_trait::async_trait]
        impl crate::ai::AiProvider for MockVerificationProvider {
            async fn generate_content(
                &self,
                _request: crate::ai::AiRequest,
            ) -> anyhow::Result<crate::ai::AiResponse> {
                Ok(crate::ai::AiResponse {
                    content: Some(
                        r#"{
                            "findings": [
                                {
                                    "problem": "migration: pre-existing missing vmstate subsection guard",
                                    "severity": "Medium",
                                    "severity_explanation": "Existed before this commit.",
                                    "preexisting": true,
                                    "locations": []
                                },
                                {
                                    "problem": "virtio: newly introduced guest index without bounds check",
                                    "severity": "High",
                                    "severity_explanation": "Introduced by this patch.",
                                    "preexisting": false,
                                    "locations": []
                                }
                            ],
                            "inconclusive_concerns": [],
                            "dismissed_concerns": []
                        }"#
                        .to_string(),
                    ),
                    thought: None,
                    thought_signature: None,
                    tool_calls: None,
                    usage: None,
                    truncated: false,
                })
            }

            fn get_capabilities(&self) -> crate::ai::ProviderCapabilities {
                crate::ai::ProviderCapabilities {
                    model_name: "mock".to_string(),
                    context_window_size: 1000,
                }
            }
        }

        let temp_dir = tempfile::tempdir().unwrap();
        let prompts_dir = temp_dir.path().join("prompts");
        std::fs::create_dir_all(&prompts_dir).unwrap();
        std::fs::write(prompts_dir.join("false-positive-guide.md"), "").unwrap();
        std::fs::write(prompts_dir.join("severity.md"), "").unwrap();

        let provider = std::sync::Arc::new(MockVerificationProvider);
        let tools =
            std::sync::Arc::new(crate::toolbox::ToolBox::new(temp_dir.path().to_path_buf()));
        let env = crate::workflow::stage::WorkflowEnv {
            provider,
            tools,
            base_dir: &prompts_dir,
            context_tag: None,
        };

        let mut state = QemuPatchReviewState {
            all_concerns: vec![json!({
                "stage": "security",
                "stages": ["security"],
                "prompts": ["review-core.md"],
                "description": "candidate"
            })],
            ..Default::default()
        };

        let stage = verification_stage(1, 0.0);
        stage.execute(&env, &mut state, None).await.unwrap();

        assert_eq!(state.findings.len(), 1);
        assert_eq!(
            state.findings[0]["problem"],
            "virtio: newly introduced guest index without bounds check"
        );
        assert_eq!(state.findings[0]["stage"], "security");
        assert_eq!(state.findings[0]["stages"], json!(["security"]));
        assert_eq!(state.findings[0]["prompts"], json!(["review-core.md"]));
        assert_eq!(state.concerns.len(), 1);
        assert_eq!(
            state.concerns[0]["description"],
            "migration: pre-existing missing vmstate subsection guard"
        );
        assert_eq!(state.concerns[0]["preexisting"], true);
        assert_eq!(state.concerns[0]["stage"], "security");
        assert_eq!(state.concerns[0]["stages"], json!(["security"]));
        assert_eq!(state.concerns[0]["prompts"], json!(["review-core.md"]));
        // Verification keeps the raw, ID-tagged inputs intact for the review
        // map and records its own verified outputs separately.
        assert_eq!(
            state.all_concerns,
            vec![json!({
                "stage": "security",
                "stages": ["security"],
                "prompts": ["review-core.md"],
                "description": "candidate"
            })]
        );
        assert_eq!(state.verification_findings.len(), 2);

        // When report_preexisting is true, the verified pre-existing finding
        // is also retained in findings, and state.concerns appends without
        // clearing earlier items.
        let mut state_with_preexisting = QemuPatchReviewState {
            report_preexisting: true,
            all_concerns: vec![json!({"description": "candidate"})],
            concerns: vec![json!({"description": "earlier concern", "preexisting": true})],
            ..Default::default()
        };
        stage
            .execute(&env, &mut state_with_preexisting, None)
            .await
            .unwrap();
        assert_eq!(state_with_preexisting.findings.len(), 2);
        assert_eq!(state_with_preexisting.findings[0]["preexisting"], true);
        assert_eq!(state_with_preexisting.findings[1]["preexisting"], false);
        assert_eq!(state_with_preexisting.concerns.len(), 2);
        assert_eq!(
            state_with_preexisting.concerns[0]["description"],
            "earlier concern"
        );
        assert_eq!(
            state_with_preexisting.concerns[1]["description"],
            "migration: pre-existing missing vmstate subsection guard"
        );
    }

    #[test]
    fn test_qemu_stage_output_validators() {
        let state = QemuPatchReviewState::default();
        let ver_stage = verification_stage(20, 0.0);

        // Missing top-level arrays or stray inner objects must fail.
        assert!(ver_stage.output_format.validate("{}", &state).is_err());
        assert!(
            ver_stage
                .output_format
                .validate(r#"{"file": "a.c"}"#, &state)
                .is_err()
        );

        // Malformed findings or dismissed_concerns in verification must fail.
        let err = ver_stage
            .output_format
            .validate(
                r#"{"findings": [{"file": "a.c"}], "inconclusive_concerns": [], "dismissed_concerns": []}"#,
                &state,
            )
            .expect_err("finding missing problem must fail");
        assert!(err.contains("findings[0]"));

        let err = ver_stage
            .output_format
            .validate(
                r#"{"findings": [{"problem": "virtio: bug", "severity": "High", "severity_explanation": "explain", "preexisting": false}], "inconclusive_concerns": [], "dismissed_concerns": []}"#,
                &state,
            )
            .expect_err("finding missing locations must fail");
        assert!(err.contains("locations"));

        // Valid outputs succeed.
        assert!(
            ver_stage
                .output_format
                .validate(
                    r#"{"findings": [{"problem": "virtio: missing bounds check", "severity": "High", "severity_explanation": "Unchecked guest index", "preexisting": false, "locations": []}], "inconclusive_concerns": [], "dismissed_concerns": []}"#,
                    &state
                )
                .is_ok()
        );

        let pv_ok = PostVerificationOutput {
            findings: vec![json!({
                "problem": "virtio: missing bounds check",
                "severity": "High",
                "severity_explanation": "Unchecked guest index",
                "preexisting": false,
                "locations": []
            })],
            dismissed_concerns: vec![],
        };
        assert!(
            crate::workflows::linux_patch_review::validate_post_verification_batch_output(
                &pv_ok, 1
            )
            .is_ok()
        );
        assert!(
            crate::workflows::linux_patch_review::validate_post_verification_batch_output(
                &pv_ok, 2
            )
            .is_err()
        );

        let pv_bad = PostVerificationOutput {
            findings: vec![json!({"file": "a.c"})],
            dismissed_concerns: vec![],
        };
        assert!(
            crate::workflows::linux_patch_review::validate_post_verification_batch_output(
                &pv_bad, 1
            )
            .is_err()
        );
    }

    #[test]
    fn test_qemu_post_verification_stage_preserves_existing_state() {
        let batch = vec![json!({
            "type": "Concurrency Hazard",
            "description": "Candidate deadlock in foo()",
            "estimated_severity": "High",
        })];
        let stage = post_verification_stage("post-verification-1", batch, 10, 0.0);
        let mut state = QemuPatchReviewState {
            findings: vec![json!({
                "problem": "virtio: earlier finding",
                "severity": "High",
                "preexisting": false,
            })],
            concerns: vec![json!({
                "type": "Pre-existing Issue",
                "description": "Old issue",
                "preexisting": true,
            })],
            deduplicated_dismissed_concerns: vec![json!({
                "description": "Earlier dismissed concern",
                "reasoning": "Already proved safe",
            })],
            ..Default::default()
        };

        let output = PostVerificationOutput {
            findings: vec![
                json!({
                    "problem": "virtio: new post-verified finding",
                    "severity": "High",
                    "preexisting": false,
                }),
                json!({
                    "problem": "migration: post-verified pre-existing",
                    "severity": "Medium",
                    "severity_explanation": "Old missing subsection guard",
                    "preexisting": true,
                }),
            ],
            dismissed_concerns: vec![json!({
                "description": "Disproved inconclusive concern",
                "reasoning": "Caller holds the BQL",
            })],
        };

        (stage.reducer)(&mut state, output);

        assert_eq!(state.findings.len(), 2);
        assert_eq!(state.findings[0]["problem"], "virtio: earlier finding");
        assert_eq!(
            state.findings[1]["problem"],
            "virtio: new post-verified finding"
        );
        assert_eq!(state.concerns.len(), 2);
        assert_eq!(state.concerns[0]["description"], "Old issue");
        assert_eq!(
            state.concerns[1]["description"],
            "migration: post-verified pre-existing"
        );
        assert_eq!(state.deduplicated_dismissed_concerns.len(), 2);
        assert_eq!(
            state.deduplicated_dismissed_concerns[0]["description"],
            "Earlier dismissed concern"
        );
        assert_eq!(
            state.deduplicated_dismissed_concerns[1]["description"],
            "Disproved inconclusive concern"
        );
    }
}
