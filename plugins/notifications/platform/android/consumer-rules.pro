# frust-notifications Android module keep rules
#
# Shipped as `consumerProguardFiles` (see `build.gradle.kts`), so a consuming app
# inherits them automatically. The failures these prevent are release-only: a debug
# build never reproduces them.
#
# `FrustNotificationsHost` is never referenced from a consuming app's Kotlin or Java.
# The Rust side loads it through the application classloader (`ClassLoader.loadClass`),
# calls its statics over JNI and implements its `nativeOnTap`. Without this rule a
# minified build strips or renames it and every call fails.
-keep class dev.frust.notifications.FrustNotificationsHost { *; }

# The manifest-declared components. AGP keeps these already; this is belt-and-braces
# against a consuming app's own rule-set surprises.
-keep class dev.frust.notifications.FrustNotificationsInitProvider { *; }
-keep class dev.frust.notifications.FrustNotificationsReceiver { *; }
