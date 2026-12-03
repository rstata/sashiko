+++
title = "Runtime2 (FER)"
paths = ["core/engine/runtime2/", "projects/viaduct/oss/core/engine/runtime2/"]
symbols = ["Engine2", "Resolution", "Assumptions", "EngineResult", "EngineOutputData", "EngineInputData"]
+++
# Runtime2: maintainer notes

- Runtime2 is alpha. Production code lives in `src/main`; numbered reference resolvers (resolver06-08 queue family, resolver21-23 coroutine family), generators and correctness machinery live in unpublished `src/testFixtures`. Do not flag fixture code as production defects.
- A semantic feature is established first in the queue family, then the coroutine family, then production `Resolution`. A change to `Resolution` semantics without the ladder counterparts deserves a question, not automatically a finding.
- Keep semantic domains distinct: open `ObjectEngineResult.Key` vs `ObjectKey` vs `GroundKey`; client demand vs resolver input demand vs successor demand. Crossing domains must use an explicit operation; reusing one representation because two values coincide is a defect.
- Result occurrence is identity: equal node IDs, coordinates or arguments in different roots or paths are distinct occurrences. Caching and batching must not redefine identity.
- `Assumptions` is immutable; request-local state belongs in operation/task contexts.
- Engine API overloads Kotlin `String` for String/ID/enum; conversions between output data and engine results must be schema-directed and isolated in adapters.
- Documentation under `impldocs` is declarative, one physical line per paragraph; `impldocs/evidence` is historical and must not be mechanically modernized. Ignore the `tla` directory.
