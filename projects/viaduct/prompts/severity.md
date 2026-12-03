# Severity Levels

Calibrate every validated finding to one of `Critical`, `High`, `Medium` or
`Low`, based on what the change does to GraphQL responses served by Viaduct
and to the tenants and services that embed it.

> Viaduct sits between every Airbnb client and the backend services. A bug
> that returns the wrong data, bypasses an access check, or leaks internal
> details reaches users directly; a bug that fails one request loudly is far
> less harmful than one that silently returns a plausible wrong answer.

## Critical

- An access checker is skipped, evaluated against the wrong object or
  occurrence, or its failure is swallowed so that a field returns data the
  caller is not allowed to see.
- A response contains another request's, user's or object's data (cross-
  occurrence batching or caching that merges distinct occurrences, shared
  mutable state across requests).
- Internal exception messages, stack traces, or service internals are
  exposed to clients in `errors[].message` or `extensions`.
- A change that makes a whole class of operations fail or hang in
  production (startup/bootstrap failure for valid tenant configs, deadlock,
  a delivery stream that never completes).

## High

- Silent wrong-but-plausible data: wrong null propagation, a field that
  resolves to a stale or default value, errors dropped so the client sees
  `null` with no error.
- `CancellationException`, `InterruptedException` or `Error` converted into a
  GraphQL error or swallowed, breaking structured concurrency or timeouts.
- `@defer`/incremental delivery that loses, duplicates, or never completes a
  pending group.
- Binary-incompatible change to a `@StableApi` surface or the tenant API
  without a deprecation path.
- `runtime` and `runtime2` diverge on behaviour observable through the
  Engine API.

## Medium

- Errors with wrong `path`, wrong classification (`FrameworkException` vs
  `TenantResolverException`), or misleading messages.
- Hot-path performance regressions (per-field allocation or O(N^2) work,
  defeated batching) with measurable effect at production QPS.
- Missing test coverage for a behaviour change in engine semantics that the
  shared contracts should pin down.
- Resource leaks (unclosed streams, un-cancelled jobs) that need unusual
  input to trigger.

## Low

- Minor defects with no wrong data and no failure: imprecise log message,
  dead code, redundant checks, KDoc that contradicts the code.
- Missing tests for behaviour that is already correct.
