# Verification

Compare the actual contract at the parent and target revisions. Check all
affected callers, including generated adapters when relevant. Confirm that
the values, configuration, or execution sequence required for a finding can
occur in a supported use. Use the release API and repository documentation at
the reviewed revision to establish where a guarantee applies.

Dismiss a candidate with concrete code evidence that rules out the failure.
When the evidence is incomplete, identify the exact question that remains.
Treat language-specific behavior and compatibility separately when the public
Kotlin and Java contracts differ.
