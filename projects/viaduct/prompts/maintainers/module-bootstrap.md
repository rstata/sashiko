+++
title = "Viaduct module bootstrap"
paths = ["core/tenant/ksp/", "core/javaapi/registry-apt/", "core/shared/bootstrap/", "gradle-plugins/module/", "gradle-plugins/module-java/", "projects/viaduct/oss/core/tenant/ksp/", "projects/viaduct/oss/core/javaapi/registry-apt/", "projects/viaduct/oss/core/shared/bootstrap/", "projects/viaduct/oss/gradle-plugins/module/", "projects/viaduct/oss/gradle-plugins/module-java/"]
symbols = ["AssembleTenantModuleConfigFileTask", "TenantModuleInjectorFactory"]
+++

Follow module descriptors from generation through Gradle resource assembly
to packaged and local runtime discovery. Check that the manifest path and
identity agree at each boundary. Exercise incremental edits and deletions
when task inputs, outputs, or assembly rules change. A clean build alone
cannot establish that stale descriptors are removed.

Sources in airbnb/viaduct:
- impldocs/execution-registry-ksp-pipeline.md
- impldocs/execution-registry-bootstrap.md
- core/shared/bootstrap/README.md
