# frust-notifications FCM module keep rules
#
# Shipped as `consumerProguardFiles` (see `build.gradle.kts`), so a consuming app
# inherits them automatically. The failures these prevent are release-only: a debug
# build never reproduces them.
#
# The Rust side loads `FrustNotificationsFcm` through the application classloader
# (`ClassLoader.loadClass`), calls its statics over JNI and implements its `native*`
# methods. Without this rule a minified build strips or renames it.
-keep class dev.frust.notifications.fcm.FrustNotificationsFcm { *; }

# The manifest-declared components. AGP keeps these already; this is belt-and-braces
# against a consuming app's own rule-set surprises.
-keep class dev.frust.notifications.fcm.FrustNotificationsFcmInitProvider { *; }
-keep class dev.frust.notifications.fcm.FrustNotificationsMessagingService { *; }
