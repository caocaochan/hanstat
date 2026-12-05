import java.util.Locale
import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application") version "9.5.3"
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21"
}

val desktopAssets = rootProject.layout.projectDirectory.dir("../assets")
val releaseTag = providers.environmentVariable("YEDU_RELEASE_TAG").orNull
val nativeReaderProof = providers.gradleProperty("yedu.nativeReader").map(String::toBoolean).getOrElse(false)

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

abstract class BuildReaderProof @Inject constructor(private val commands: ExecOperations) : DefaultTask() {
    @get:InputFile @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val script: RegularFileProperty
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection
    @get:Input abstract val ndkPath: Property<String>
    @get:OutputDirectory abstract val jniOutput: DirectoryProperty
    @get:OutputDirectory abstract val kotlinOutput: DirectoryProperty

    @TaskAction
    fun build() {
        commands.exec {
            commandLine(
                "pwsh", "-NoProfile", "-File", script.get().asFile.path,
                "-Ndk", ndkPath.get(),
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
        if (nativeReaderProof) testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".preview"
            versionNameSuffix = "-preview"
            if (nativeReaderProof) ndk.abiFilters += "arm64-v8a"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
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

    if (nativeReaderProof) {
        sourceSets.named("androidTest") {
            kotlin.directories.add("src/nativeReaderTest/kotlin")
        }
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

    if (nativeReaderProof && variant.name == "debug") {
        val repo = rootProject.layout.projectDirectory.dir("..")
        val proof = tasks.register<BuildReaderProof>("buildReaderProof") {
            script.set(rootProject.layout.projectDirectory.file("build-native-reader.ps1"))
            sources.from(
                repo.file("Cargo.toml"), repo.file("Cargo.lock"),
                repo.dir("crates/android-reader"), repo.dir("crates/reading-core"),
                repo.file("data/TSCharacters.txt"), repo.file("data/STCharacters.txt"), repo.file("data/STPhrases.txt"),
            )
            ndkPath.set(providers.environmentVariable("YEDU_ANDROID_NDK").orElse(
                rootProject.layout.projectDirectory.dir(".tooling/android-ndk-r30").asFile.path,
            ))
            jniOutput.set(layout.buildDirectory.dir("generated/readerProof/jni"))
            kotlinOutput.set(layout.buildDirectory.dir("generated/readerProof/kotlin"))
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(proof, BuildReaderProof::jniOutput)
        variant.sources.kotlin?.addGeneratedSourceDirectory(proof, BuildReaderProof::kotlinOutput)
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.11.01"))
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.core:core-ktx:1.19.0")
    debugImplementation("androidx.compose.ui:ui-tooling")
    if (nativeReaderProof) {
        debugImplementation("net.java.dev.jna:jna:5.19.1@aar")
        androidTestImplementation("androidx.test:runner:1.7.0")
        androidTestImplementation("androidx.test.ext:junit:1.3.0")
    }
}
