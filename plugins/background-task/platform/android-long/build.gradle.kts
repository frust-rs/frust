// `frust-background-task`'s optional long-task side: a `com.android.library` module beside
// `platform/android`, holding the foreground service behind `frust::LongTask`
// (`FrustLongTaskService`) and the host the Rust backend calls (`FrustLongTaskHost`). It is
// separate because its service types need Play-restricted permissions that only an app that
// runs long tasks should declare. By hand:
//
//     // android/settings.gradle.kts
//     include(":frust-background-task-long")
//     project(":frust-background-task-long").projectDir =
//         frustLocalDir("frust.plugin.frust-background-task-long.dir")
//
//     // android/app/build.gradle.kts
//     implementation(project(":frust-background-task-long"))
//
// The base module is still needed: it declares `FOREGROUND_SERVICE`. The app declares the
// two type permissions named in this module's `AndroidManifest.xml`, and
// `android.permission.POST_NOTIFICATIONS`. The `long-task` feature declares all three;
// the notification permission is declared, not requested.
plugins {
    id("com.android.library")
}

android {
    // Differs from the base module's namespace, as AGP requires. The Kotlin package, which
    // the JNI names are built from, is `dev.frust.backgroundtask` in both.
    namespace = "dev.frust.backgroundtask.longtask"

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
    // `androidx.core` comes from the embedding module's own `api(...)` declaration, so this
    // module adds no version of its own.
    implementation(project(":frust-embedding"))
}
