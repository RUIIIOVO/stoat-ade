plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val workspace = rootProject.projectDir.parentFile
val rustLibs = layout.buildDirectory.dir("generated/rust/jniLibs")
val abis = providers.gradleProperty("stoatAbis").orElse("arm64-v8a,x86_64")

android {
    namespace = "dev.stoat.mobile"
    compileSdk = 35
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.stoat.mobile"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters.addAll(abis.get().split(",")) }
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    buildTypes {
        getByName("debug") { applicationIdSuffix = ".debug" }
        create("preview") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += "release"
        }
    }
    sourceSets["main"].apply {
        res.srcDir(workspace.resolve("assets/logo/android/res"))
        jniLibs.srcDir(rustLibs)
    }
    buildFeatures { compose = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging {
        resources.excludes += "META-INF/versions/9/OSGI-INF/MANIFEST.MF"
    }
}

kotlin { jvmToolchain(17) }

val rust by tasks.registering(Exec::class) {
    workingDir(workspace)
    inputs.files(fileTree(workspace.resolve("crates")) {
        include("**/*.rs", "**/Cargo.toml", "**/*.proto")
    }, "build.gradle.kts", "../rust.py", workspace.resolve("Cargo.lock"), workspace.resolve("Cargo.toml"))
    inputs.file(workspace.resolve("scripts/release_cargo.py"))
    listOf("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_RUSTFLAGS",
        "CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS", "CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS"
    ).forEach { key ->
        inputs.property(key, providers.environmentVariable(key).map { "set:$it" }.orElse("unset"))
    }
    inputs.property("abis", abis)
    inputs.property("relayUrl", providers.environmentVariable("STOAT_RELAY_URL")
        .map { "set:$it" }.orElse("unset"))
    outputs.dir(rustLibs)
    val python = if (System.getProperty("os.name").startsWith("Windows")) "python" else "python3"
    val ndk = System.getenv("ANDROID_NDK_HOME") ?: android.sdkDirectory.resolve("ndk/" + android.ndkVersion).path
    commandLine(python, "android/rust.py", ndk, rustLibs.get().asFile, abis.get())
}
tasks.named("preBuild").configure { dependsOn(rust) }

tasks.register<Copy>("exportApk") {
    dependsOn("assemblePreview")
    from(layout.buildDirectory.file("outputs/apk/preview/app-preview.apk"))
    into(workspace.resolve("target/dist"))
    rename { "Stoat-android.apk" }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2025.05.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-ktx:2.8.7")
    implementation("androidx.camera:camera-camera2:1.4.2")
    implementation("androidx.camera:camera-lifecycle:1.4.2")
    implementation("androidx.camera:camera-view:1.4.2")
    implementation("com.google.zxing:core:3.5.3")
    listOf("commonmark", "commonmark-ext-gfm-tables", "commonmark-ext-autolink", "commonmark-ext-gfm-strikethrough").forEach {
        implementation("org.commonmark:$it:0.33.0")
    }
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation(platform("androidx.compose:compose-bom:2025.05.01"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
}
