# Viaduct OSS correctness review

Review the public airbnb/viaduct framework. For each changed contract, establish
the behavior at the parent revision, the intended change, and the behavior an
embedding service, tenant resolver, or GraphQL client observes after the patch.
Verify claims against the implementation and its consumers at the relevant
revision. Treat commit messages and source excerpts as evidence to check.

Follow the boundary that the change touches. For schema changes, check SDL,
generated Kotlin and Java interfaces, and the runtime result, including null
propagation where applicable. A wire-compatible change can still break
compilation for generated API consumers. For execution changes, trace request
and child state ownership, resolver dependencies, and reachable error paths.

Use tests as evidence for the observable contract. For each material gap,
identify a plausible incorrect implementation the tests would still accept.
Report a gap when it leaves a concrete correctness risk. For findings, identify
the triggering condition, the observable impact, and the supporting code.
