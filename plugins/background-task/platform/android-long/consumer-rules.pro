# frust-background-task long-task Android module keep rules
#
# Shipped as `consumerProguardFiles` (see `build.gradle.kts`). The failures these
# prevent are release-only: a debug build never reproduces them.
#
# `FrustLongTaskHost` is loaded by name from Rust, which calls its statics over JNI
# and implements its two native callbacks. R8 sees no reference to it.
-keep class dev.frust.backgroundtask.FrustLongTaskHost { *; }

# The manifest-declared service. AGP keeps manifest components; this is
# belt-and-braces against a consuming app's own rule-set surprises.
-keep class dev.frust.backgroundtask.FrustLongTaskService { *; }
