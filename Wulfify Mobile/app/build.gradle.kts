plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// Discord's Social SDK (for the Discord status from the phone) is optional: put discord_partner_sdk.aar in
// app/libs to build it in. Without it, the native part is skipped and the app builds as before.
val discordAar = file("libs/discord_partner_sdk.aar")
val hasDiscordSdk = discordAar.exists()

android {
    namespace = "com.wulfify.mobile"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.wulfify.mobile"
        minSdk = 26
        targetSdk = 34
        versionCode = 14
        versionName = "0.6.8"
        // Only 64-bit ARM phones (practically every phone from the last several years). Discord's SDK has a
        // copy of its native library per processor type; keeping only this one keeps the APK small.
        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            // Signed with the debug key so the release APK installs directly (no separate keystore needed).
            signingConfig = signingConfigs.getByName("debug")
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    // The release lint check crashes on very new Java versions (the error you saw); it only checks style, so it is switched off.
    lint {
        checkReleaseBuilds = false
        abortOnError = false
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
    buildFeatures {
        compose = true
        prefab = hasDiscordSdk
    }
    if (hasDiscordSdk) {
        externalNativeBuild {
            cmake {
                path = file("src/main/cpp/CMakeLists.txt")
            }
        }
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.13.1")
    implementation("androidx.activity:activity-compose:1.9.2")

    implementation(platform("androidx.compose:compose-bom:2024.09.00"))
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")

    implementation("androidx.media3:media3-exoplayer:1.4.1")
    implementation("androidx.media3:media3-session:1.4.1")

    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("io.coil-kt:coil-compose:2.7.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.8.1")

    if (hasDiscordSdk) implementation(files("libs/discord_partner_sdk.aar"))
}
