import java.util.Locale
import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application") version "9.5.3"
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21"
}

val desktopAssets = rootProject.layout.projectDirectory.dir("../assets")
val releaseTag = providers.environmentVariable("YEDU_RELEASE_TAG").orNull
val readerAbis = providers.gradleProperty("yedu.androidAbis").orElse("arm64-v8a,armeabi-v7a,x86_64,x86")
val ndkRevision = "30.0.16248370"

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

abstract class BuildNativeReader @Inject constructor(private val commands: ExecOperations) : DefaultTask() {
    @get:InputFile @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val script: RegularFileProperty
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection
    @get:Input abstract val ndkPath: Property<String>
    @get:Input abstract val abis: Property<String>
    @get:OutputDirectory abstract val jniOutput: DirectoryProperty
    @get:OutputDirectory abstract val kotlinOutput: DirectoryProperty

    @TaskAction
    fun build() {
        commands.exec {
            commandLine(
                "pwsh", "-NoProfile", "-File", script.get().asFile.path,
                "-Ndk", ndkPath.get(),
                "-Abis", abis.get(),
                "-JniOutput", jniOutput.get().asFile.path,
                "-KotlinOutput", kotlinOutput.get().asFile.path,
            )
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
        buildConfigField("boolean", "PERFORMANCE_BENCHMARK", "false")
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk.abiFilters += readerAbis.get().split(',')
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".preview"
            versionNameSuffix = "-preview"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
        create("benchmark") {
            initWith(getByName("release"))
            applicationIdSuffix = ".benchmark"
            versionNameSuffix = "-benchmark"
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += listOf("release")
            buildConfigField("boolean", "PERFORMANCE_BENCHMARK", "true")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    sourceSets.named("androidTest") {
        kotlin.directories.add("src/nativeReaderTest/kotlin")
    }
}

val nativeReader = tasks.register<BuildNativeReader>("buildNativeReader") {
    val repo = rootProject.layout.projectDirectory.dir("..")
    val localNdk = rootProject.layout.projectDirectory.dir(".tooling/android-ndk-r30").asFile
    script.set(rootProject.layout.projectDirectory.file("build-native-reader.ps1"))
    sources.from(
        repo.file("Cargo.toml"), repo.file("Cargo.lock"),
        repo.dir("crates/android-reader"), repo.dir("crates/reading-core"),
        repo.file("data/TSCharacters.txt"), repo.file("data/STCharacters.txt"), repo.file("data/STPhrases.txt"),
        repo.file("data/HSK30-2025.tsv"), repo.file("data/HSK30-2021.tsv"), repo.file("data/HSK20-2012.tsv"),
        repo.file("data/TOCFL-2024.tsv"), repo.file("data/Korean-curriculum-words.tsv"),
        repo.file("data/Duru-catalogue.tsv"), repo.file("data/Slow-Chinese-timings.json"),
    )
    ndkPath.set(providers.environmentVariable("YEDU_ANDROID_NDK").orElse(
        if (localNdk.isDirectory) providers.provider { localNdk.path }
        else androidComponents.sdkComponents.sdkDirectory.map { it.dir("ndk/$ndkRevision").asFile.path },
    ))
    abis.set(readerAbis)
    jniOutput.set(layout.buildDirectory.dir("generated/nativeReader/jni"))
    kotlinOutput.set(layout.buildDirectory.dir("generated/nativeReader/kotlin"))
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

    variant.sources.jniLibs?.addGeneratedSourceDirectory(nativeReader, BuildNativeReader::jniOutput)
    variant.sources.kotlin?.addGeneratedSourceDirectory(nativeReader, BuildNativeReader::kotlinOutput)
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.11.01"))
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.core:core-ktx:1.19.0")
    implementation("androidx.camera:camera-camera2:1.7.0")
    implementation("androidx.camera:camera-lifecycle:1.7.0")
    implementation("androidx.camera:camera-view:1.7.0")
    implementation("androidx.media3:media3-exoplayer:1.6.1")
    implementation("androidx.media3:media3-session:1.6.1")
    implementation("androidx.media3:media3-common:1.6.1")
    implementation("com.google.zxing:core:3.5.4")
    debugImplementation("androidx.compose.ui:ui-tooling")
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
}
