pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
    // Newer than the R8 9.5.29 inside Android Gradle plugin 9.5.3, which broke ReaderScreen in release
    // 2026.12.30.00 (VerifyError); 9.5.31 fixes a register allocator bug. Remove once the plugin brings
    // 9.5.39 or later.
    buildscript {
        repositories { google() }
        dependencies { classpath("com.android.tools:r8:9.5.39") }
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "Yedu"
include(":app")
