+++
title = "Engine (runtime, runtime2, api, wiring)"
paths = ["core/engine/", "projects/viaduct/oss/core/engine/"]
symbols = ["Engine", "EngineFactory", "FieldResolverExecutor", "NodeResolverExecutor", "CheckerExecutor", "ExecutionParameters", "IViaductInstrumentation", "ViaductResolverInstrumentation", "ObjectEngineResult*", "ExecutionHandle"]
+++
# Engine: maintainer notes

- When a contract or helper is used by both `runtime` and `runtime2`, check callers and implementations in both. Define shared contracts by what callers need; do not make one engine imitate the other's concrete mechanics.
- Avoid shared conditionals that always pick one behaviour for `runtime` and another for `runtime2` (including a boolean fixed to opposite values per engine). Such behaviour usually belongs in the engine implementations behind an existing interface. The conditional alone is not a defect; question it.
- Regressions observable through the Engine API should be covered by the shared feature-test contracts under `core/engine/api/src/testFixtures/kotlin/viaduct/engine/runtime/execution/` (for example `RequiredSelectionsContract`) with a runner per engine. Extend the narrowest existing contract.
- Instrumentation implementations own metric definitions, tags and emission. Distinguish logical loads, loader dispatches and actual tenant calls; their counts differ.
- Error boundaries: `PassthroughException` and `TenantException` pass through framework boundaries; `VirtualMachineError`, `InterruptedException` and coroutine cancellation must propagate.
- `@defer` / incremental delivery: every pending id must complete exactly once.
