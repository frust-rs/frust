# frust-share Android module keep rules
#
# Shipped as `consumerProguardFiles` (see `build.gradle.kts`), so a consuming
# app inherits them automatically. The failures these prevent are
# release-only: a debug build never reproduces them.
#
# `dev.frust.share.FrustShareHost` is never referenced from a consuming app's
# Kotlin or Java. The Rust side loads it through the application classloader
# (`ClassLoader.loadClass`), calls its statics over JNI and implements its
# `nativeOnShareResult`. R8 sees no reference, so without this rule a minified
# build strips or renames it, and file shares and shares with a result fail.
-keep class dev.frust.share.FrustShareHost { *; }

# The export is bound by the names of this class and method.
-keepclassmembers class dev.frust.share.FrustShareHost {
    native void nativeOnShareResult(long, int, java.lang.String);
}

# The manifest-declared FileProvider subclass and the receiver of the chooser's
# report. AGP keeps manifest components; this is belt-and-braces against a
# consuming app's own rule-set surprises.
-keep class dev.frust.share.FrustShareFileProvider { *; }
-keep class dev.frust.share.FrustShareResultReceiver { *; }
