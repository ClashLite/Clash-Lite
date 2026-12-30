plugins {
    id("com.android.application") version "8.11.0"
    id("org.jetbrains.kotlin.android") version "2.1.21"
    id("org.jetbrains.kotlin.plugin.compose") version "2.1.21"
}

// Keep one ABI in each APK. Other targets must not overwrite the ARM64
// Dev APK or leave native objects in its generated source directory.
val runtimeAbi = providers.gradleProperty("clashLiteAbi").getOrElse("arm64-v8a")
require(runtimeAbi in setOf("arm64-v8a", "armeabi-v7a", "x86_64")) { "Unsupported ABI: $runtimeAbi" }
if (runtimeAbi != "arm64-v8a") {
    layout.buildDirectory.set(layout.projectDirectory.dir("build/abi/$runtimeAbi"))
}
val concordCli = providers.gradleProperty("clashLiteConcord").orNull?.let {
    rootDir.parentFile.resolve(it).also { path ->
        require(path.isFile && path.resolveSibling("libconcord.so").isFile) {
            "Expected a Concord CLI and sibling libconcord.so for $runtimeAbi"
        }
    }
}

// Official identity is opt-in and never signs or installs anything. Only release
// tasks exist in this configuration. The default build remains the independent Dev.
val upgradeCode = providers.gradleProperty("clashLiteUpgradeCode").orNull?.toInt()?.also {
    require(it in 8..2_100_000_000) { "Upgrade versionCode must be greater than 7" }
}
// Use one experimental Dev APK on Android 8.0, 8.1 and 9. Production still requires API 29.
val runtimeApi = providers.gradleProperty("clashLiteMinApi").orNull?.toInt() ?: 29
require(runtimeApi == 29 || (upgradeCode == null && runtimeApi == 26)) {
    "Only the isolated Dev build supports the API 26 experiment"
}
// Side-by-side size measurements use the Dev application ID and Android debug
// certificate. The shared runtime path is opt-in, never inferred from disk.
val measureDev = providers.gradleProperty("clashLiteMeasureDev").orNull?.toBooleanStrict() ?: false
val sharedCore = providers.gradleProperty("clashLiteSharedCore").orNull?.let {
    rootDir.parentFile.resolve(it).also { path -> require(path.isFile) { "Missing shared Concord input" } }
}
require(sharedCore == null || concordCli == null) { "Select one Concord source" }
require(!measureDev || upgradeCode == null) { "Dev measurements cannot use the upgrade identity" }
require(sharedCore == null || measureDev) { "Shared Concord requires -PclashLiteMeasureDev=true" }
val clientVersion = rootDir.parentFile.resolve("Cargo.toml").readLines()
    .dropWhile { it.trim() != "[workspace.package]" }.first { it.startsWith("version = ") }
    .substringAfter('=').trim().removeSurrounding("\"")

// 仅复制许可与独立的浏览器检测页，避免把整个桌面资源目录带进 Android 包。
val androidAssets by tasks.registering(Sync::class) {
    into(layout.buildDirectory.dir("generated/mobileAssets"))
    into("tools") { from("../../assets") { include("webrtc-check.html") } }
    into("notices") {
        from("../../third_party") { include("Concord-LICENSE.txt", "Concord-THIRD_PARTY_NOTICES.md") }
        from("../../assets/ui") { include("LICENSE-lucide.txt") }
        from("../../assets/marks") { include("LICENSE-devicon.txt") }
        from("../../assets/flags") { include("LICENSE-flag-icons.txt") }
    }
}

// Render desktop flags and site marks on the build host. R references keep
// resources shrink-safe without reflective lookups or SVG code on the phone.
val regionAssets = layout.buildDirectory.dir("generated/regionAssets")
val androidFlags by tasks.registering(Exec::class) {
    workingDir(rootDir.parentFile)
    inputs.files("../../Cargo.lock", "../../crates/clashlite-regions/Cargo.toml",
        "../../crates/clashlite-regions/examples/android_flags.rs")
    inputs.dir("../../assets/flags")
    inputs.dir("../../assets/marks")
    outputs.dir(regionAssets)
    // Keep previously generated aliases out of incremental builds after deduplication.
    doFirst {
        regionAssets.get().dir("res/drawable-nodpi").asFileTree
            .matching { include("region_flag_??.png", "mark_*.png") }.forEach { check(it.delete()) }
    }
    commandLine("cargo", "run", "--quiet", "--locked", "-p", "clashlite-regions",
        "--example", "android_flags", "--", regionAssets.get().asFile)
}

val compactGeo by tasks.registering(Exec::class) {
    workingDir(rootDir.parentFile)
    inputs.files("../../scripts/android_compose.py", "../../scripts/android.py", "../../scripts/geodata.lock")
    inputs.dir("../../assets/geo")
    val aar = layout.buildDirectory.file("generated/compact/geodata-bundle.aar")
    outputs.file(aar)
    commandLine(providers.gradleProperty("python").orElse("python").get(),
        "scripts/android_compose.py", "--compact-geo", "--output", aar.get().asFile)
}

android {
    namespace = "app.clashlite"
    compileSdk = 36
    ndkVersion = "27.2.12479018"
    androidResources { localeFilters += listOf("en", "zh") }
    // The language selected in Settings also works offline after installing a bundle.
    bundle.language.enableSplit = false
    defaultConfig {
        applicationId = if (upgradeCode == null) "app.clashlite.android" else "app.clashlite"
        manifestPlaceholders["clashLiteLabel"] = if (upgradeCode == null) "ClashLite Dev" else "ClashLite"
        ndk { abiFilters += runtimeAbi }
        minSdk = runtimeApi
        targetSdk = 36
        versionCode = upgradeCode ?: 5
        versionName = clientVersion
    }
    if (upgradeCode != null) {
        sourceSets.getByName("release").manifest.srcFile("src/upgrade/AndroidManifest.xml")
    }
    sourceSets.getByName("main") {
        java.srcDir("../java/src")
        java.srcDir(regionAssets.map { it.dir("java") })
        res.srcDir(regionAssets.map { it.dir("res") })
        assets.srcDir(layout.buildDirectory.dir("generated/mobileAssets"))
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
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
        if (measureDev) create("measure") {
            initWith(getByName("release"))
            matchingFallbacks += listOf("release")
            signingConfig = signingConfigs.getByName("debug")
        }
    }
}

androidComponents.beforeVariants { variant ->
    if (measureDev && variant.buildType != "measure") variant.enable = false
    if (upgradeCode != null && variant.buildType != "release") variant.enable = false
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    testImplementation("junit:junit:4.13.2")
    if (sharedCore != null) implementation(files(compactGeo))
    else implementation(files("../libs/geodata-bundle.aar"))
    // The fallback relay declares minSdk 29. Earlier devices hand the TUN to
    // Concord directly. Do not override a dependency's manifest requirement.
    if (runtimeApi >= 29) implementation(files("../libs/hev-socks5-tunnel.aar"))
    implementation(platform("androidx.compose:compose-bom:2025.06.01"))
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.compose.material3:material3")
}

// Cargo owns incremental invalidation, including assets read from build.rs.
val prepareEngine by tasks.registering(Exec::class) {
    workingDir(rootDir.parentFile)
    commandLine(providers.gradleProperty("python").orElse("python").get(),
        "scripts/android_compose.py", "--abi", runtimeAbi, "--min-api", runtimeApi.toString(),
        "--output", layout.buildDirectory.dir("generated/engine").get().asFile)
    if (upgradeCode != null) args("--upgrade-code", upgradeCode.toString())
    if (sharedCore != null) args("--shared-core", sharedCore)
    if (concordCli != null) args("--concord", concordCli)
}
tasks.named("preBuild") { dependsOn(prepareEngine, androidAssets, androidFlags) }

val devVariant = if (measureDev) "measure" else "debug"
val variantSuffix = devVariant.replaceFirstChar { it.uppercase() }
val verifyDevRuntime by tasks.registering(Exec::class) {
    dependsOn("package$variantSuffix")
    workingDir(rootDir.parentFile)
    commandLine(providers.gradleProperty("python").orElse("python").get(), "scripts/android_compose.py",
        "--abi", runtimeAbi, "--min-api", runtimeApi.toString(),
        "--output", layout.buildDirectory.dir("generated/engine").get().asFile,
        "--verify-apk", layout.buildDirectory.file("outputs/apk/$devVariant/app-$devVariant.apk").get().asFile)
}
tasks.matching { it.name == "assemble$variantSuffix" }.configureEach { dependsOn(verifyDevRuntime) }
