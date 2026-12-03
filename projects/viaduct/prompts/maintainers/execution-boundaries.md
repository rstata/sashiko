+++
title = "Viaduct execution boundaries"
paths = ["core/engine/", "core/shared/errors/", "projects/viaduct/oss/core/engine/", "projects/viaduct/oss/core/shared/errors/"]
symbols = ["ExecutionHandle", "EngineExecutionContext", "TenantResolverException"]
+++

Resolver-driven subqueries reuse parent request state through an opaque
ExecutionHandle. They isolate root result memoization from the parent and
sibling selections. Check the ownership of every state component a patch
copies, derives, or shares.

At executor entry points, trace errors to the tenant call or framework
operation that produced them. Check wrapper normalization at both boundaries
and preserve propagation of CancellationException and InterruptedException
according to the executor error boundary contract.

Sources in airbnb/viaduct:
- impldocs/subquery-execution.md
- core/shared/errors/impldocs/executor-error-boundaries.md
