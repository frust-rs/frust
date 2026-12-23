// `frust-notifications`' optional Firebase Cloud Messaging side, for the plugin's `fcm`
// cargo feature: a `com.android.library` module beside `platform/android`, which it uses
// and never changes. An app that does not include it resolves no Firebase artifact. It is
// wired like the base module (`frust plugin add notifications --feature fcm`, or by hand):
//
//     // android/settings.gradle.kts
//     include(":frust-notifications-fcm")
//     project(":frust-notifications-fcm").projectDir =
//         frustLocalDir("frust.plugin.frust-notifications-fcm.dir")
//
//     // android/app/build.gradle.kts
//     implementation(project(":frust-notifications-fcm"))
//
// The `com.google.gms.google-services` plugin is deliberately not applied: the app gives
// the Firebase values to `configure_fcm` at run time.
plugins {
    id("com.android.library")
}

android {
    // Baked into the JNI symbol and class names the Rust side uses, so it never moves.
    namespace = "dev.frust.notifications.fcm"

    // Identical to the app template, `frust-embedding` and every other plugin module
    // (`docs/DEVELOPMENT.md`'s Platform-Support Policy) - keep them in lockstep.
    compileSdk = 36

    defaultConfig {
        minSdk = 29

        // The R8 keep rules travel with this module. See `consumer-rules.pro`.
        consumerProguardFiles("consumer-rules.pro")
    }

    buildFeatures {
        buildConfig = false
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    // Foreground messages are posted through this module's `FrustNotificationsHost`.
    implementation(project(":frust-notifications"))

    // An exact pin, without the BoM. Resolved from Google's Maven repository, which the
    // app template declares.
    implementation("com.google.firebase:firebase-messaging:26.0.3")
}
