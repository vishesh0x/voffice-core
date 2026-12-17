plugins {
    // The shared module (document, sheet and slide models, readers and writers, the Rust core's bindings) is plain
    // Kotlin/JVM so every platform build (Android, desktop) can use it as it is.
    alias(libs.plugins.kotlin.jvm) apply false
}
