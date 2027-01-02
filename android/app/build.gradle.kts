import java.io.File
import java.net.URI
import java.security.MessageDigest
import java.util.Locale
import javax.inject.Inject
import javax.xml.parsers.DocumentBuilderFactory
import org.w3c.dom.Element
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application") version "9.5.3"
    id("org.jetbrains.kotlin.plugin.compose") version "2.5.0"
}

val desktopAssets = rootProject.layout.projectDirectory.dir("../assets")
val releaseTag = providers.environmentVariable("YEDU_RELEASE_TAG").orNull
// No 32-bit x86: only old emulators run it on Android 10+.
// Local dev defaults to arm64-v8a (3x faster); CI and tagged releases build all 3 ABIs.
val isCiOrRelease = releaseTag != null || providers.environmentVariable("CI").isPresent
val defaultAbis = if (isCiOrRelease) "arm64-v8a,armeabi-v7a,x86_64" else "arm64-v8a"
val readerAbis = providers.gradleProperty("yedu.androidAbis").orElse(defaultAbis)
// Release builds in CI (YEDU_RELEASE_TAG set) make one APK per ABI; other builds stay one APK.
val abiSplits = providers.gradleProperty("yedu.abiSplits").map { it.toBoolean() }.orElse(releaseTag != null)
// -Pyedu.scratch installs beside the preview app with data of its own, for tests that write or delete.
val scratch = providers.gradleProperty("yedu.scratch").isPresent
// A scratch app of another version (-Pyedu.scratchVersion=2099.01.01.00), to test updates.
val appVersion = releaseTag ?: providers.gradleProperty("yedu.scratchVersion").orNull?.takeIf { scratch }
val ndkRevision = "30.0.16248370"

// Compile the shared 24-unit drawings into path data, without runtime file I/O.
abstract class GenerateReedIcons : DefaultTask() {
    @get:InputDirectory @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val source: DirectoryProperty
    @get:OutputDirectory abstract val kotlinOutput: DirectoryProperty

    @TaskAction
    fun generate() {
        val dir = source.get().asFile
        val xml = DocumentBuilderFactory.newInstance().apply {
            setFeature("http://apache.org/xml/features/disallow-doctype-decl", true)
        }.newDocumentBuilder()
        val names = sortedMapOf<String, String>()
        val entries = dir.listFiles()!!.filter { it.extension == "svg" }.sorted().map { file ->
            val stem = file.nameWithoutExtension
            require(stem.matches(Regex("[a-z]+(-[a-z]+)*"))) { file }
            val id = stem.split('-').joinToString("") { it.replaceFirstChar(Char::uppercaseChar) }
            names[stem] = id
            val svg = xml.parse(file).documentElement
            require(svg.getAttribute("viewBox") == "0 0 24 24") { file }
            val nodes = svg.childNodes
            val paths = (0 until nodes.length).mapNotNull { nodes.item(it) as? Element }.map { path ->
                require(path.tagName == "path" && !path.hasAttribute("transform")) { file }
                val data = path.getAttribute("d")
                require(data.matches(Regex("[MmLlHhVvCcSsQqTtAaZz0-9., +\\-]+"))) { file }
                val width = if (path.getAttribute("fill") == "currentColor") 0f else {
                    require(path.getAttribute("stroke") == "currentColor" && path.getAttribute("fill") == "none") { file }
                    path.getAttribute("stroke-width").toFloat()
                }
                "ReedPath(\"$data\", ${width}f)"
            }
            require(paths.isNotEmpty()) { file }
            "    $id(${paths.joinToString()})"
        }
        dir.resolve("aliases.txt").forEachLine { line ->
            val (alias, stem) = line.split(' ')
            require(names.put(alias, names.getValue(stem)) == null) { line }
        }
        val target = kotlinOutput.file("Glyph.kt").get().asFile
        target.parentFile.mkdirs()
        target.printWriter().use { out ->
            out.println("package io.github.caocaochan.hanstat")
            out.println("internal enum class Glyph(vararg val paths: ReedPath) {")
            out.println(entries.joinToString(",\n") + ";")
            out.println("    companion object { fun named(key: String) = when (key) {")
            names.forEach { (key, id) -> out.println("        \"$key\" -> $id") }
            out.println("        else -> Pending\n    } }\n}")
        }
    }
}

val reedIcons = tasks.register<GenerateReedIcons>("generateReedIcons") {
    source.set(desktopAssets.dir("icons/reed"))
    kotlinOutput.set(layout.buildDirectory.dir("generated/reed/kotlin"))
}

abstract class GenerateBrandAssets : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val inputsToBundle: ConfigurableFileCollection

    @get:OutputDirectory abstract val resOutput: DirectoryProperty
    @get:OutputDirectory abstract val assetOutput: DirectoryProperty

    @TaskAction
    fun bundle() {
        for (file in inputsToBundle.files) {
            val name = file.name.lowercase(Locale.ROOT).replace('-', '_')
            val target = when (file.extension) {
                "ttf" -> resOutput.file("font/$name")
                "png" -> resOutput.file("drawable-nodpi/${file.nameWithoutExtension}_icon.png")
                "webp" -> assetOutput.file("vn/$name")
                "md" -> assetOutput.file(file.name)
                "svg" -> assetOutput.file("achievements/${file.parentFile.name}/${file.name}")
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
    @get:Input abstract val profile: Property<String>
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
                "-Profile", profile.get(),
            )
        }
    }
}

// A warning is fixed when it appears. What is meant to be ignored says so: `val _ = …`, or @Suppress with the reason.
kotlin {
    compilerOptions {
        allWarningsAsErrors = true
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
        versionCode = appVersion?.replace(".", "")?.toInt() ?: 1
        versionName = appVersion ?: "0.1.0-stage0"
        buildConfigField("boolean", "PERFORMANCE_BENCHMARK", "false")
        // Built-in sample books exist only in test builds (preview, benchmark), never in releases.
        buildConfigField("boolean", "SAMPLE_BOOKS", "false")
        buildConfigField("boolean", "EREADER_BUILD", "false")
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        if (!abiSplits.get()) ndk.abiFilters += readerAbis.get().split(',')
    }

    flavorDimensions += "device"
    productFlavors {
        create("standard") {
            dimension = "device"
            isDefault = true
            buildConfigField("boolean", "EREADER_BUILD", "false")
        }
        create("ereader") {
            dimension = "device"
            applicationIdSuffix = ".ereader"
            versionNameSuffix = "-ereader"
            buildConfigField("boolean", "EREADER_BUILD", "true")
        }
    }

    splits {
        abi {
            isEnable = abiSplits.get()
            reset()
            include(*readerAbis.get().split(',').toTypedArray())
            isUniversalApk = false
        }
    }

    buildTypes {
        debug {
            applicationIdSuffix = if (scratch) ".scratch" else ".preview"
            versionNameSuffix = "-preview"
            buildConfigField("boolean", "SAMPLE_BOOKS", "true")
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
        create("benchmark") {
            initWith(getByName("release"))
            applicationIdSuffix = if (scratch) ".scratch" else ".benchmark"
            versionNameSuffix = "-benchmark"
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += listOf("release")
            buildConfigField("boolean", "PERFORMANCE_BENCHMARK", "true")
            buildConfigField("boolean", "SAMPLE_BOOKS", "true")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    sourceSets.named("androidTest") {
        kotlin.directories.add("src/nativeReaderTest/kotlin")
    }
    // The screens that show and measure test data, there without the slowness of a debug build.
    sourceSets.named("benchmark") {
        kotlin.directories.add("src/debug/java")
    }
}

composeCompiler {
    stabilityConfigurationFiles.add(layout.projectDirectory.file("compose_stability.conf"))
}

val repoDir = rootProject.layout.projectDirectory.dir("..")
val localNdkDir = rootProject.layout.projectDirectory.dir(".tooling/android-ndk-r30").asFile
val resolvedNdkPath = providers.environmentVariable("YEDU_ANDROID_NDK").orElse(
    if (localNdkDir.isDirectory) providers.provider { localNdkDir.path }
    else androidComponents.sdkComponents.sdkDirectory.map { it.dir("ndk/$ndkRevision").asFile.path },
)

fun registerNativeReaderTask(variantName: String, cargoProfile: String) =
    tasks.register<BuildNativeReader>(
        "buildNativeReader" + variantName.split('-').joinToString("") { it.replaceFirstChar(Char::uppercase) }
    ) {
        script.set(rootProject.layout.projectDirectory.file("build-native-reader.ps1"))
        sources.from(
            repoDir.file("Cargo.lock"),
            repoDir.dir("crates/android-reader"), repoDir.dir("crates/reading-core"), repoDir.dir("crates/analysis"),
            repoDir.dir("crates/dict"), repoDir.dir("crates/hanconv"), repoDir.dir("crates/comics"), repoDir.dir("crates/ocr"),
            repoDir.dir("crates/reader-bindgen"),
            repoDir.dir("crates/sync"), repoDir.dir("crates/stats"), repoDir.dir("crates/progress"), repoDir.dir("crates/media"),
            repoDir.dir("crates/review"), repoDir.dir("crates/update"),
            repoDir.file("data/CEDICT-words.txt"), repoDir.file("data/chengyu.txt"), repoDir.file("data/extra-words.txt"),
            repoDir.file("data/normative-words.txt"), repoDir.file("data/Korean-curriculum-grammar.tsv"),
            repoDir.file("data/TSCharacters.txt"), repoDir.file("data/STCharacters.txt"), repoDir.file("data/STPhrases.txt"),
            repoDir.file("data/HSK30-2025.tsv"), repoDir.file("data/HSK30-2021.tsv"), repoDir.file("data/HSK20-2012.tsv"),
            repoDir.file("data/TOCFL-2024.tsv"), repoDir.file("data/Korean-curriculum-words.tsv"),
            repoDir.file("data/JLPT-Waller.tsv"), repoDir.file("data/Jiten-Novel.tsv.gz"), repoDir.file("data/Kanji-grades.tsv"),
            repoDir.file("data/CEFR-en.tsv"), repoDir.file("data/CEFR-de.tsv"), repoDir.file("data/CEFR-fr.tsv"),
            repoDir.file("data/CEFR-es.tsv"), repoDir.file("data/CEFR-id.tsv"),
            repoDir.file("data/en-forms.tsv.gz"), repoDir.file("data/de-forms.tsv.gz"),
            repoDir.file("data/fr-forms.tsv.gz"), repoDir.file("data/es-forms.tsv.gz"),
            repoDir.file("data/id-morph.tsv.gz"),
            repoDir.file("data/en-pos-v1.hpos.gz"), repoDir.file("data/de-pos-v1.hpos.gz"),
            repoDir.file("data/fr-pos-v1.hpos.gz"), repoDir.file("data/es-pos-v1.hpos.gz"),
            repoDir.file("data/id-pos-v1.hpos.gz"),
            repoDir.file("data/separable-words.txt"),
            repoDir.file("data/Characters-zh.txt"), repoDir.file("data/Characters-ja.txt"),
            repoDir.file("data/Duru-catalogue.tsv"), repoDir.file("data/Slow-Chinese-timings.json"),
            repoDir.file("android/app/src/main/assets/jjwxc/glyf_map.json"),
        )
        ndkPath.set(resolvedNdkPath)
        abis.set(readerAbis)
        profile.set(cargoProfile)
        jniOutput.set(layout.buildDirectory.dir("generated/nativeReader/$variantName/jni"))
        kotlinOutput.set(layout.buildDirectory.dir("generated/nativeReader/$variantName/kotlin"))
    }

/**
 * Kiwi's Android binding (Java API + `libKiwiJava.so` for arm64-v8a and
 * x86_64), the release asset the desktop's Kiwi version comes from, pinned
 * by SHA-256. Android cannot load native code downloaded at run time, so
 * the runtime ships in the APK; the 98 MB model is downloaded on request.
 */
abstract class FetchPinned : DefaultTask() {
    @get:Input abstract val url: Property<String>
    @get:Input abstract val sha256: Property<String>
    @get:OutputFile abstract val output: RegularFileProperty

    @TaskAction
    fun fetch() {
        val target = output.get().asFile
        fun sha(file: File): String {
            val digest = MessageDigest.getInstance("SHA-256")
            file.inputStream().use { input ->
                val buf = ByteArray(1 shl 16)
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    digest.update(buf, 0, n)
                }
            }
            return digest.digest().joinToString("") { b -> "%02x".format(b) }
        }
        if (target.isFile && sha(target) == sha256.get()) return
        target.parentFile.mkdirs()
        val part = File(target.path + ".part")
        URI(url.get()).toURL().openStream().use { input -> part.outputStream().use { out -> input.copyTo(out) } }
        val got = sha(part)
        if (got != sha256.get()) {
            part.delete()
            throw GradleException("${url.get()} has SHA-256 $got, expected ${sha256.get()}")
        }
        if (target.exists()) target.delete()
        if (!part.renameTo(target)) throw GradleException("Cannot move ${part.path} to ${target.path}")
    }
}

val fetchKiwi = tasks.register<FetchPinned>("fetchKiwiAndroid") {
    url.set("https://github.com/bab2min/Kiwi/releases/download/v0.26.0/kiwi-android-v0.26.0.aar")
    sha256.set("72a80227added45e2ad10b3436f29b2bef0beed84eac94b3f7c87f4dd572c672")
    output.set(rootProject.layout.projectDirectory.file(".tooling/kiwi/kiwi-android-v0.26.0.aar"))
}

val fetchOnyxSdk = tasks.register<FetchPinned>("fetchOnyxSdkDevice") {
    url.set("http://repo.boox.com/repository/maven-public/com/onyx/android/sdk/onyxsdk-device/1.3.8/onyxsdk-device-1.3.8.aar")
    sha256.set("6380b6af16ad0a52e6b034d9f997382b2ba2176de3f4c9f925da8ce841d3447c")
    output.set(rootProject.layout.projectDirectory.file(".tooling/onyx/onyxsdk-device-1.3.8.aar"))
}

/**
 * ONNX Runtime for the text in comics, Microsoft's own build. Only its C
 * library is packed: `crates/ocr` calls it directly, without the Java API.
 */
abstract class UnpackOnnxRuntime @Inject constructor(
    private val archives: ArchiveOperations,
    private val files: FileSystemOperations,
) : DefaultTask() {
    @get:InputFile @get:PathSensitive(PathSensitivity.NONE) abstract val aar: RegularFileProperty
    @get:Input abstract val abis: Property<String>
    @get:OutputDirectory abstract val jniOutput: DirectoryProperty

    @TaskAction
    fun unpack() {
        files.sync {
            from(archives.zipTree(aar)) {
                abis.get().split(',').forEach { include("jni/$it/libonnxruntime.so") }
                eachFile { path = path.removePrefix("jni/") }
                includeEmptyDirs = false
            }
            into(jniOutput)
        }
    }
}

val fetchOnnxRuntime = tasks.register<FetchPinned>("fetchOnnxRuntimeAndroid") {
    url.set("https://repo1.maven.org/maven2/com/microsoft/onnxruntime/onnxruntime-android/1.22.0/onnxruntime-android-1.22.0.aar")
    sha256.set("04a4617a9c797cf49225595e45b5546081cb34c86ac817581141577d3b7dbfe2")
    output.set(rootProject.layout.projectDirectory.file(".tooling/onnxruntime/onnxruntime-android-1.22.0.aar"))
}

val unpackOnnxRuntime = tasks.register<UnpackOnnxRuntime>("unpackOnnxRuntimeAndroid") {
    aar.set(fetchOnnxRuntime.flatMap { it.output })
    abis.set(readerAbis)
    jniOutput.set(layout.buildDirectory.dir("generated/onnxruntime/jni"))
}

val nativeReaderTasks = mutableMapOf<String, TaskProvider<BuildNativeReader>>()
val prebuiltNativeReader = providers.gradleProperty("yedu.prebuiltNativeReader").orNull

androidComponents.onVariants { variant ->
    variant.sources.kotlin?.addGeneratedSourceDirectory(reedIcons, GenerateReedIcons::kotlinOutput)
    val brand = tasks.register<GenerateBrandAssets>("generate${variant.name.replaceFirstChar { it.uppercase() }}BrandAssets") {
        inputsToBundle.from(
            rootProject.layout.projectDirectory.file("../CHANGELOG.md"),
            rootProject.layout.projectDirectory.file("../data/Review-NOTICE.txt"),
            rootProject.layout.projectDirectory.file("../data/Strokes-NOTICE.txt"),
            desktopAssets.dir("vn").asFileTree.matching { include("*.webp") },
            desktopAssets.file("lastingtales.png"),
            desktopAssets.dir("achievements").asFileTree.matching { include("*/*.svg") },
            desktopAssets.dir("fonts").asFileTree.matching {
                include("Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf", "Inter-LICENSE.txt")
            },
        )
        resOutput.set(layout.buildDirectory.dir("generated/brand/${variant.name}/res"))
        assetOutput.set(layout.buildDirectory.dir("generated/brand/${variant.name}/assets"))
    }
    variant.sources.res?.addGeneratedSourceDirectory(brand, GenerateBrandAssets::resOutput)
    // Launcher icons (Settings > Appearance > App icon), used as they are:
    // each design's adaptive and density-specific mipmaps, named yedu_<design>.
    desktopAssets.dir("icons").asFile.listFiles()?.sorted()?.forEach { design ->
        val res = design.resolve("android/res")
        if (res.isDirectory) variant.sources.res?.addStaticSourceDirectory(res.path)
    }
    variant.sources.assets?.addGeneratedSourceDirectory(brand, GenerateBrandAssets::assetOutput)

    // CI builds the Rust library once across ABIs and passes the outputs in via
    // -Pyedu.prebuiltNativeReader; local/combined builds share one task per Cargo profile.
    if (prebuiltNativeReader != null) {
        val prebuiltDir = File(prebuiltNativeReader)
        val jniDir = File(prebuiltDir, "jni")
        val kotlinDir = File(prebuiltDir, "kotlin")
        require(jniDir.isDirectory && kotlinDir.isDirectory) {
            "yedu.prebuiltNativeReader must contain jni/ and kotlin/: $prebuiltNativeReader"
        }
        variant.sources.jniLibs?.addStaticSourceDirectory(jniDir.path)
        variant.sources.kotlin?.addStaticSourceDirectory(kotlinDir.path)
    } else {
        val buildTypeKey = variant.buildType ?: "release"
        val nativeProfile = if (buildTypeKey == "debug" && !isCiOrRelease) "android-dev" else "android-release"
        val nativeTask = nativeReaderTasks.getOrPut(nativeProfile) {
            registerNativeReaderTask(nativeProfile, nativeProfile)
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(nativeTask, BuildNativeReader::jniOutput)
        variant.sources.kotlin?.addGeneratedSourceDirectory(nativeTask, BuildNativeReader::kotlinOutput)
    }
    // Reads the text in comics.
    variant.sources.jniLibs?.addGeneratedSourceDirectory(unpackOnnxRuntime, UnpackOnnxRuntime::jniOutput)
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material3.adaptive:adaptive:1.3.0")
    implementation("androidx.compose.material3.adaptive:adaptive-layout:1.3.0")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.core:core-ktx:1.20.0")
    implementation("androidx.core:core-splashscreen:1.2.0")
    // "Read on the web": page messages, the script at the start of a page, a profile of its own.
    implementation("androidx.webkit:webkit:1.18.0")
    implementation("androidx.profileinstaller:profileinstaller:1.4.1")
    // CameraX and ZXing QR scanning ship only in the standard flavor; the ereader flavor
    // strips them for smaller APKs on E-Ink hardware. Kiwi ships in both flavors and is
    // opt-in at runtime (gated to >= 4 GB RAM devices on ereader).
    "standardImplementation"("androidx.camera:camera-camera2:1.7.0")
    "standardImplementation"("androidx.camera:camera-lifecycle:1.7.0")
    "standardImplementation"("androidx.camera:camera-view:1.7.0")
    implementation("androidx.media3:media3-exoplayer:1.11.2")
    implementation("androidx.media3:media3-session:1.11.2")
    implementation("androidx.media3:media3-common:1.11.2")
    "standardImplementation"("com.google.zxing:core:3.6.0")
    debugImplementation("androidx.compose.ui:ui-tooling")
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    implementation(files(fetchKiwi.flatMap { it.output }).builtBy(fetchKiwi))
    // Onyx/Boox official EPD, frontlight, and contrast SDK — shipped only in the ereader flavor.
    // HiddenApiBypass lets onyxsdk-device resolve Boox's View/ViewUpdateHelper hooks on Android 11+ (targetSdk 36).
    "ereaderImplementation"(files(fetchOnyxSdk.flatMap { it.output }).builtBy(fetchOnyxSdk))
    "ereaderImplementation"("com.alibaba.fastjson2:fastjson2:2.0.48.android8")
    "ereaderImplementation"("org.lsposed.hiddenapibypass:hiddenapibypass:6.2")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
}
