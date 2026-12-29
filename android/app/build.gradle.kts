plugins {
    id("com.android.application") version "8.11.0"
    id("org.jetbrains.kotlin.android") version "2.1.21"
    id("org.jetbrains.kotlin.plugin.compose") version "2.1.21"
}

android {
    namespace = "app.clashlite"
    compileSdk = 36
    ndkVersion = "27.2.12479018"
    androidResources { localeFilters += listOf("en", "zh") }
    defaultConfig {
        applicationId = "app.clashlite.android"
        ndk { abiFilters += "arm64-v8a" }
        minSdk = 29
        targetSdk = 36
        versionCode = 5
        versionName = "0.6.2"
    }
    sourceSets.getByName("main") {
        java.srcDir("../java/src")
        res.srcDir("../res")
        jniLibs.srcDir(layout.buildDirectory.dir("generated/engine"))
    }
    packaging {
        jniLibs.useLegacyPackaging = true
        // Cargo/NDK or the prepared AAR has already stripped these. A second pass changes
        // the Concord bytes after Rust has pinned their digest, making startup fail.
        jniLibs.keepDebugSymbols += setOf("**/libconcord.so", "**/libconcord_mobile.so",
            "**/liblite.so", "**/libenhance.so", "**/libclashlite_android_ffi.so")
    }
    buildFeatures { aidl = true; compose = true; buildConfig = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    testImplementation("junit:junit:4.13.2")
    implementation(files("../libs/geodata-bundle.aar", "../libs/hev-socks5-tunnel.aar"))
    implementation(platform("androidx.compose:compose-bom:2025.06.01"))
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.compose.material3:material3")
}

// Cargo owns incremental invalidation, including assets read from build.rs.
val prepareEngine by tasks.registering(Exec::class) {
    workingDir(rootDir.parentFile)
    commandLine(providers.gradleProperty("python").orElse("python").get(),
        "scripts/android_compose.py", "--output", layout.buildDirectory.dir("generated/engine").get().asFile)
}
tasks.named("preBuild") { dependsOn(prepareEngine) }

val verifyDevRuntime by tasks.registering(Exec::class) {
    dependsOn("packageDebug")
    workingDir(rootDir.parentFile)
    commandLine(providers.gradleProperty("python").orElse("python").get(), "scripts/android_compose.py",
        "--output", layout.buildDirectory.dir("generated/engine").get().asFile,
        "--verify-apk", layout.buildDirectory.file("outputs/apk/debug/app-debug.apk").get().asFile)
}
tasks.matching { it.name == "assembleDebug" }.configureEach { dependsOn(verifyDevRuntime) }
