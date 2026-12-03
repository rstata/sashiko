+++
title = "General"
paths = ["*"]
symbols = []
+++
# General: maintainer notes

- Do not flag formatting, naming, or import order: ktlint and detekt (`detekt-viaduct.yml`) run in CI.
- `kotlinx.coroutines.runBlocking`, shaded `graphql.com.google.*` imports and `com.google.inject.Inject`/`Singleton` are forbidden by detekt; flag them only when the patch adds them in a path detekt does not cover.
- Pull requests should be one logical change; call out unrelated refactoring only when it obscures the fix or changes behaviour.
- Commit messages carry a `[public]...[/public]` block that becomes the OSS commit message after Copybara export; check it describes the actual change and contains nothing Airbnb-internal (internal hostnames, service names, ticket links).
- A behaviour change needs a test that would fail without it. Name the specific missing case.
- Tests use JUnit 5 for basic assertions and Kotest only where JUnit lacks a matcher; flag any other assertion library.
- Create MockK mocks inside each test or parameter invocation; shared reusable MockK mocks are discouraged.
