plugins {
    id("com.android.application") version "9.2.0"
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21"
}

// 与旧 Android 客户端共用本机的专用校验值。未配置的构建不提供组件预览入口。
val previewAccess = providers.gradleProperty("clashLiteDebugAccessFile").orNull?.let { file(it) }
    ?: providers.environmentVariable("LOCALAPPDATA").orNull?.let { file("$it/ClashLite-Signing/debug-access.txt") }
val previewVerifier = previewAccess?.let { providers.fileContents(layout.file(provider { it })).asText.orNull }
    ?.trim().orEmpty()
require(previewVerifier.isEmpty() || previewVerifier.matches(Regex("[a-zA-Z0-9+/]{22}==[.][a-zA-Z0-9+/]{43}=")))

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
if (upgradeCode != null) {
    // Never let a later incremental Dev task reuse release-only JNI inputs.
    // AIDL writes the path verbatim into Java comments. On Windows a folder
    // beginning with lowercase u can become an invalid Unicode escape.
    layout.buildDirectory.set(layout.projectDirectory.dir("build/migration/$runtimeAbi"))
}
// The app, JNI and CI read the same Android 9 baseline. Fail on stale -P overrides.
val runtimeApi = providers.gradleProperty("clashLiteMinApi").get().toInt()
require(runtimeApi == 28) { "ClashLite requires minimum API 28" }
// Side-by-side size measurements use the Dev application ID and Android debug
// certificate. The shared runtime path is opt-in, never inferred from disk.
val measureDev = providers.gradleProperty("clashLiteMeasureDev").orNull?.toBooleanStrict() ?: false
val sharedCore = providers.gradleProperty("clashLiteSharedCore").orNull?.let {
    rootDir.parentFile.resolve(it).also { path -> require(path.isFile) { "Missing shared Concord input" } }
}
require(sharedCore == null || concordCli == null) { "Select one Concord source" }
require(!measureDev || upgradeCode == null) { "Dev measurements cannot use the upgrade identity" }
require(upgradeCode == null || sharedCore != null) {
    "Official builds require the verified shared Concord runtime"
}
val sharedDigest = providers.gradleProperty("clashLiteSharedDigest").orNull
// An explicit shared library can also exercise the migration runtime in
// debuggable Dev without changing its package ID, certificate or update source.
if (sharedCore != null && upgradeCode != null) {
    require(sharedDigest != null && Regex("[0-9a-f]{64}").matches(sharedDigest)) {
        "Pass the SHA-256 of libconcord_mobile.so from the matching Dev APK"
    }
} else {
    require(sharedDigest == null) { "A measured digest is only used for a shared upgrade" }
}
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
        from("../../.local/liquid-glass-compose") {
            include("LICENSE", "NOTICE")
            rename { "liquid-glass-$it.txt" }
        }
        from("../../.local/liquid-glass-compose/liquid-glass/src/commonMain/resources/META-INF") {
            include("LICENSE-liquid-glass-web.txt")
        }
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
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    ndkVersion = "27.2.12479018"
    androidResources { localeFilters += listOf("en", "zh") }
    // The language selected in Settings also works offline after installing a bundle.
    bundle.language.enableSplit = false
    defaultConfig {
        applicationId = if (upgradeCode == null) "app.clashlite.android" else "app.clashlite"
        buildConfigField("String", "PREVIEW_VERIFIER", "\"$previewVerifier\"")
        manifestPlaceholders["clashLiteLabel"] = if (upgradeCode == null) "ClashLite Dev" else "ClashLite"
        manifestPlaceholders["clashLiteUpdates"] = (upgradeCode != null).toString()
        ndk { abiFilters += runtimeAbi }
        minSdk = runtimeApi
        targetSdk = 36
        testInstrumentationRunner = "app.clashlite.android.EditorCheck"
        versionCode = upgradeCode ?: 5
        versionName = clientVersion
    }
    if (upgradeCode != null) {
        sourceSets.getByName("release").manifest.srcFile("src/upgrade/AndroidManifest.xml")
    }
    sourceSets.getByName("main") {
        java.directories += "../java/src"
        kotlin.directories += regionAssets.get().dir("java").asFile.path
        res.directories += regionAssets.get().dir("res").asFile.path
        assets.directories += layout.buildDirectory.dir("generated/mobileAssets").get().asFile.path
        res.directories += "../res"
        jniLibs.directories += layout.buildDirectory.dir("generated/engine").get().asFile.path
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
    // Concord owns the TUN directly. The legacy relay requires API 29.
    implementation(platform("androidx.compose:compose-bom:2025.06.01"))
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.compose.material3:material3")
    implementation("io.github.ershisiqiaomingyue:liquid-glass:0.2.0")
}

// Cargo owns incremental invalidation, including assets read from build.rs.
val prepareEngine by tasks.registering(Exec::class) {
    workingDir(rootDir.parentFile)
    commandLine(providers.gradleProperty("python").orElse("python").get(),
        "scripts/android_compose.py", "--abi", runtimeAbi, "--min-api", runtimeApi.toString(),
        "--output", layout.buildDirectory.dir("generated/engine").get().asFile)
    if (upgradeCode != null) args("--upgrade-code", upgradeCode.toString())
    if (measureDev) args("--minified")
    if (sharedCore != null) args("--shared-core", sharedCore)
    if (sharedDigest != null) args("--shared-digest", sharedDigest)
    if (concordCli != null) args("--concord", concordCli)
}
tasks.named("preBuild") { dependsOn(prepareEngine, androidAssets, androidFlags) }

// Check the final manifest and archive of each enabled variant, including
// unsigned migration candidates. Only a later signing step may distribute one.
val variants = when {
    upgradeCode != null -> listOf("release")
    measureDev -> listOf("measure")
    else -> listOf("debug", "release")
}
for (variant in variants) {
    val suffix = variant.replaceFirstChar { it.uppercase() }
    val filename = if (variant == "release") "app-release-unsigned.apk" else "app-$variant.apk"
    val verifyRuntime = tasks.register<Exec>("verify${suffix}Runtime") {
        dependsOn("package$suffix")
        workingDir(rootDir.parentFile)
        commandLine(providers.gradleProperty("python").orElse("python").get(), "scripts/android_compose.py",
            "--abi", runtimeAbi, "--min-api", runtimeApi.toString(), "--version", clientVersion,
            "--output", layout.buildDirectory.dir("generated/engine").get().asFile,
            "--verify-apk", layout.buildDirectory.file("outputs/apk/$variant/$filename").get().asFile)
        if (upgradeCode != null) args("--upgrade-code", upgradeCode.toString())
        if (variant != "debug") args("--minified")
    }
    tasks.matching { it.name == "assemble$suffix" }.configureEach { dependsOn(verifyRuntime) }
}
