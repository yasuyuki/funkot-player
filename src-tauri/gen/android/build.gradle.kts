buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("com.android.tools.build:gradle:8.11.0")
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.2.21")
    }
}

allprojects {
    repositories {
        google()
        mavenCentral()
    }
}

// Pin Build Tools to what the Dockerfile installs.
//
// AGP 8.11 otherwise asks for its own default, 35.0.0, while the image carries
// only 36.0.0 (matching compileSdk). Gradle then reaches for dl.google.com in
// the middle of the build, so an offline build fails outright and an online one
// silently depends on a download nothing declares.
//
// Set here rather than in each module because `:tauri-android` is generated and
// not under version control, so it cannot carry the pin itself.
subprojects {
    val pinBuildTools = {
        extensions.configure<com.android.build.gradle.BaseExtension>("android") {
            buildToolsVersion = "36.0.0"
        }
    }
    pluginManager.withPlugin("com.android.application") { pinBuildTools() }
    pluginManager.withPlugin("com.android.library") { pinBuildTools() }
}

// `:tauri-android` comes from the tauri crate. It targets Java 8, which JDK 21
// reports as obsolete, and its Kotlin sources call Android APIs that are
// deprecated. Compile it for 17 like the app, and keep the crate's own compiler
// warnings out of the build log as Cargo does for registry crates.
project(":tauri-android") {
    afterEvaluate {
        extensions.configure<com.android.build.gradle.BaseExtension>("android") {
            compileOptions {
                sourceCompatibility = JavaVersion.VERSION_17
                targetCompatibility = JavaVersion.VERSION_17
            }
        }
    }
    tasks.withType<org.jetbrains.kotlin.gradle.tasks.KotlinJvmCompile>().configureEach {
        compilerOptions {
            jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
            suppressWarnings.set(true)
        }
    }
}

tasks.register("clean").configure {
    delete("build")
}

