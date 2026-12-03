# Viaduct False Positive Prevention Guide

Check these conventions before validating a finding, so that real defects are
not rationalized away and non-bugs are not reported.

## 1. Patterns that are NOT bugs

1. **Formatting, naming, import order, KDoc wording**: enforced by ktlint and
   detekt in CI. Never report these.
2. **Compile errors**: Kotlin compilation, type inference, nullability of
   Kotlin types and exhaustive `when` are checked by the compiler. Do not
   claim a patch "will not compile".
3. **Test fixtures and demo apps**: `src/test`, `src/testFixtures`,
   `demoapps/`, and the numbered `runtime2` reference resolvers
   (`resolver06`..`resolver23`) intentionally contain unusual schemas and
   resolvers. They are architectural controls, not production code.
4. **`runtime2` alpha limitations**: behaviours documented as unsupported in
   `runtime2/impldocs/integration/engine-api.md` or classified `TODO`/`N/A`
   in the feature-test comparison are known gaps, not regressions.
5. **Natural exceptions in tenant code**: tenant resolvers should throw
   ordinary exceptions (`IllegalArgumentException`, `NoSuchElementException`);
   `TenantUsageException` is for framework code detecting tenant misuse. Do
   not ask tenants to throw framework exception types.
6. **Nullable schema fields**: new GraphQL fields are nullable by default on
   purpose (nullable to non-null is safe evolution; the reverse is
   breaking). Do not ask for `!` on new fields.
7. **Catching `Exception` at a documented error boundary**: the
   `handleFrameworkErrors` / `handleTenantErrors` boundaries intentionally
   catch broadly. It is a bug only if cancellation, `Error`, or
   `PassthroughException` handling is wrong.
8. **Existing behaviour**: a defect that predates the patch is not a
   regression of this patch. Report it with `"preexisting": true` only if the
   patch does not affect its reachability; a defect in code the patch
   modifies or newly reaches is `"preexisting": false`.

## 2. Real bugs you must NOT dismiss

1. **Cancellation swallowed**: `catch (e: Exception)` or `runCatching` in a
   `suspend` path also catches `CancellationException`; it must be rethrown.
2. **Only one engine fixed**: a fix in `runtime` without the matching
   `runtime2` behaviour (or a shared contract test proving parity) is a
   finding unless the patch explains why the other engine is unaffected.
3. **Error path and null propagation**: an error recorded at a path other
   than the field that failed, or a null that propagates past the nearest
   nullable ancestor, is a real GraphQL-semantics bug even if tests pass.
4. **Batching identity**: two occurrences with equal arguments but different
   parents or paths are distinct; merging them is a correctness bug, not an
   optimization.
5. **Leaking internals**: an error message built from an exception's
   `message` or `toString()` can expose internal details to clients.
