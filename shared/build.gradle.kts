// Platform-independent core of Voffice: document / sheet / slide models, their readers and writers (docx, odt, rtf, md, txt, doc,
// pptx, odp, ppt, xlsx, ods, csv, xls), format detection and the Kotlin bindings of the Rust core. No Android framework classes:
// the Android app adds rendering, files and screens; a desktop app can add its own.
plugins {
    alias(libs.plugins.kotlin.jvm)
}

java { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

// ABIs of the native libraries, the same -Pabis property as the app (see app/build.gradle.kts).
val abiList = ((findProperty("abis") as String?) ?: "arm64-v8a,armeabi-v7a,x86_64,x86").split(",").map { it.trim() }.filter { it.isNotEmpty() }
// rust/ sits next to shared/ in voffice-core, whether this module is built from voffice-core itself or from an app
// repository (voffice-android) that includes it as :shared from a submodule or a sibling checkout.
val rustDir = projectDir.parentFile.resolve("rust")
// Where the Android native libraries go. An app repository sets voffice.jniLibsDir in its gradle.properties
// (voffice-android: app/src/rust/jniLibs); standalone, they land in shared/build/jniLibs.
val jniLibsDir = (findProperty("voffice.jniLibsDir") as String?)?.let { rootProject.file(it) }
    ?: layout.buildDirectory.dir("jniLibs").get().asFile

// Native core (Rust): builds rust/ for the app's ABIs into jniLibsDir and generates the UniFFI Kotlin bindings into
// src/rust/kotlin. Needs rustup, cargo-ndk and the Android NDK (see rust/README.md); missing Rust targets are installed.
// With -PhostOnly=true it builds only the host library and bindings (rust/build-host.sh): no NDK, no cargo-ndk —
// that is all the shared JVM tests and a desktop build need, and what voffice-core CI runs.
val hostOnly = findProperty("hostOnly") == "true" || findProperty("voffice.hostOnly") == "true"
val buildRustCore = tasks.register<Exec>("buildRustCore") {
    group = "build"
    description = "Builds the Rust core (Android ABIs, or host-only with -PhostOnly=true) and generates the UniFFI Kotlin bindings"
    workingDir = rustDir
    if (hostOnly) {
        commandLine("bash", "build-host.sh", file("src/rust/kotlin").absolutePath)
    } else {
        environment("ABIS", abiList.joinToString(" "))
        environment("NDK_VERSION", providers.gradleProperty("voffice.ndkVersion").get())
        commandLine("bash", "build-android.sh", file("src/rust/kotlin").absolutePath, jniLibsDir.absolutePath)
    }
    inputs.dir(rustDir.resolve("core/src"))
    inputs.dir(rustDir.resolve("ffi/src"))
    inputs.files(rustDir.resolve("Cargo.toml"), rustDir.resolve("Cargo.lock"), rustDir.resolve("core/Cargo.toml"), rustDir.resolve("ffi/Cargo.toml"),
        rustDir.resolve("ffi/uniffi.toml"), rustDir.resolve("build-android.sh"), rustDir.resolve("build-host.sh"))
    inputs.property("abis", abiList)
    inputs.property("hostOnly", hostOnly)
    if (!hostOnly) {
        inputs.property("ndk", providers.gradleProperty("voffice.ndkVersion"))
        outputs.dir(jniLibsDir)
    }
    outputs.dir(file("src/rust/kotlin/documents"))
}
sourceSets { main { kotlin.srcDir("src/rust/kotlin") } }
tasks.named("compileKotlin") { dependsOn(buildRustCore) }

dependencies {
    // Editable models are Compose snapshot state (the screens observe them); runtime and ui-text exist for Android and desktop JVM.
    api(platform(libs.compose.bom))
    api(libs.compose.runtime)
    api(libs.compose.ui.text)
    // Supplied by the platform: Android has its own JNA (the app adds the AAR) and the XmlPull parser; a desktop app adds jna + kxml2.
    compileOnly(libs.jna)
    compileOnly(libs.xmlpull)

    testImplementation(libs.junit)
    testImplementation(libs.jna)
    testImplementation(libs.kxml2)
}

tasks.test {
    dependsOn(buildRustCore)
    // RUSTLIB=<folder> runs the tests against another build of the library (for example target/release, for EngineBenchmark).
    systemProperty("jna.library.path", (System.getenv("RUSTLIB") ?: rustDir.resolve("target/debug").absolutePath))
    // The corpus of real files the format tests open: the single copy in this module's test resources, which the app
// repositories also load (voffice-android adds this folder to its test resources). voffice.corpusDir can override it.
    systemProperty("corpus.dir", ((findProperty("voffice.corpusDir") as String?)?.let { rootProject.file(it) }
        ?: file("src/test/resources/corpus")).absolutePath)
    // Optional folder of real-world files (too large to keep in git): ./gradlew :shared:test -Psamples=/path/to/folder
    providers.gradleProperty("samples").orNull?.let { systemProperty("samples.dir", it); outputs.upToDateWhen { false } }
    maxHeapSize = "2g"
}
