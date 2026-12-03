+++
title = "Build, dependencies, and OSS boundary"
paths = ["ALLOWED_DEPS", "build-logic/", "gradle/", "gradle-plugins/", "*.gradle.kts", "**/*.gradle.kts", "BUILD.bazel", "**/BUILD.bazel", "*.bzl", "**/*.bzl", "_infra/", "projects/viaduct/oss/ALLOWED_DEPS", "projects/viaduct/oss/build-logic/", "projects/viaduct/oss/gradle-plugins/", "projects/viaduct/oss/_infra/"]
symbols = []
+++
# Build and OSS boundary: maintainer notes

- `oss/` is exported to github.com/airbnb/viaduct by Copybara. OSS code must not depend on Airbnb-internal targets except those listed in `ALLOWED_DEPS` ("add sparingly", approval by Viaduct owners). Flag any new internal dependency, internal hostname, or internal-only path reachable from OSS sources.
- `BUILD`, `*.bzl`, `WORKSPACE*`, `MODULE.bazel` and `.bazel*` files are Treehouse-only and are not exported; Gradle is the OSS build. A change that only updates one build system needs a reason.
- Third-party classes with rapid API churn (Kotlin stdlib, kotlinx, Kotest) are excluded from the fat jars on purpose; bundling them causes `NoSuchMethodError` for consumers.
