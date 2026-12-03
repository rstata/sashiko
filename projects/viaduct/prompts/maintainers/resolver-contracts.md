+++
title = "Viaduct resolver contracts"
paths = ["core/tenant/", "core/javaapi/", "demoapps/", "projects/viaduct/oss/core/tenant/", "projects/viaduct/oss/core/javaapi/", "projects/viaduct/oss/demoapps/"]
+++

A resolver owns its output selection set. Ordinary resolvers must populate
that set. A selective resolver must populate the requested subset of its own
output set, and may be called again when additional selections become needed.
Check consistency across repeated evaluations, including list order, object
identity, and concrete types. Verify language-specific feature support in
the public Selective Resolution guide at the target revision.

Sources in airbnb/viaduct:
- docs/docs/docs/developers/resolvers/selective_resolution.md
- docs/docs/docs/developers/schema_change_management/index.md
