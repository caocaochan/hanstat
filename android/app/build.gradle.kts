import java.util.Locale

plugins {
    id("com.android.application") version "9.5.3"
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21"
}

val desktopAssets = rootProject.layout.projectDirectory.dir("../assets")
val releaseTag = providers.environmentVariable("YEDU_RELEASE_TAG").orNull

abstract class GenerateBrandAssets : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val inputsToBundle: ConfigurableFileCollection

    @get:OutputDirectory abstract val resOutput: DirectoryProperty
    @get:OutputDirectory abstract val assetOutput: DirectoryProperty

    @TaskAction
    fun bundle() {
        for (file in inputsToBundle.files) {
            val name = file.name.lowercase(Locale.ROOT).replace('-', '_')
            val target = when (file.extension) {
                "ttf" -> resOutput.file("font/$name")
                "png" -> resOutput.file("drawable-nodpi/yedu_icon.png")
                else -> assetOutput.file("licenses/${file.name}")
            }
            file.copyTo(target.get().asFile, overwrite = true)
        }
    }
}

android {
    namespace = "io.github.caocaochan.hanstat"
    compileSdk {
        version = release(37) { minorApiLevel = 1 }
    }

    defaultConfig {
        applicationId = "io.github.caocaochan.hanstat"
        minSdk = 29
        targetSdk = 36
        versionCode = releaseTag?.replace(".", "")?.toInt() ?: 1
        versionName = releaseTag ?: "0.1.0-stage0"
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".preview"
            versionNameSuffix = "-preview"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }
}

androidComponents.onVariants { variant ->
    val brand = tasks.register<GenerateBrandAssets>("generate${variant.name.replaceFirstChar { it.uppercase() }}BrandAssets") {
        inputsToBundle.from(desktopAssets.file("icon.png"), desktopAssets.dir("fonts").asFileTree.matching {
            include("Inter-Regular.ttf", "Inter-SemiBold.ttf", "Phosphor.ttf", "Phosphor-Fill.ttf", "Inter-LICENSE.txt", "Phosphor-LICENSE.txt")
        })
        resOutput.set(layout.buildDirectory.dir("generated/yedu/${variant.name}/res"))
        assetOutput.set(layout.buildDirectory.dir("generated/yedu/${variant.name}/assets"))
    }
    variant.sources.res?.addGeneratedSourceDirectory(brand, GenerateBrandAssets::resOutput)
    variant.sources.assets?.addGeneratedSourceDirectory(brand, GenerateBrandAssets::assetOutput)
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.11.01"))
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.core:core-ktx:1.19.0")
    debugImplementation("androidx.compose.ui:ui-tooling")
}
