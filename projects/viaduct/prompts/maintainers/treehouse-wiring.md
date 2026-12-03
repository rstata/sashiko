+++
title = "Treehouse resolver and hybrid wiring"
paths = ["common/viaduct/service/runtime/", "projects/viaduct/hybridtestapps/"]
+++

Compare executable schema and registry namespace ownership with both engine
entry points. Trace which metadata is available for generated Query and
Mutation roots and their children, and which code owns resolution when it is
absent. Follow nullability and error paths through the assembled GraphQL
response. For hybrid test changes, verify that the fixture uses the production
wiring path it claims to test, and independently asserts the public behavior.
