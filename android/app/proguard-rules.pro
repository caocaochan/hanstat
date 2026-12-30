# JNA (used by UniFFI Kotlin bindings to call libhanstat_android_reader.so)
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.Structure { *; }
-keepclasseswithmembernames class * extends com.sun.jna.Structure { *; }
-keep class * implements com.sun.jna.Callback { *; }
-dontwarn com.sun.jna.**

# UniFFI 0.32 JNA direct-mapped native libraries and FFI structs/callbacks only
# (allows R8 to shrink, obfuscate, and inline unused Kotlin wrappers & flavor-dead APIs)
# Each function has an object of its own (crates/reader-bindgen): those the app calls keep their
# names, by which JNA finds them in the library, and the others go.
-keepclasseswithmembernames class io.github.caocaochan.hanstat.readerbridge.** { native <methods>; }
-keep class io.github.caocaochan.hanstat.readerbridge.** extends com.sun.jna.Structure { *; }
-keep class io.github.caocaochan.hanstat.readerbridge.** implements com.sun.jna.Callback { *; }

# Kiwi's JNI code reads and writes its Java classes' fields and methods by name.
-keep class kr.pe.bab2min.** { *; }

# Plain JNI entry points (crates/android-reader/src/typeset.rs) bind by class and method name.
-keep class io.github.caocaochan.hanstat.NativeTypeset { native <methods>; }

# Onyx/Boox SDK uses reflection against device framework classes (ereader flavor only).
-keep class com.onyx.android.sdk.api.device.epd.** { *; }
-keep class com.onyx.android.sdk.api.device.eac.** { *; }
-keep class com.onyx.android.sdk.api.device.FrontLightController { *; }
-keep class com.onyx.android.sdk.api.device.GlobalContrastController { *; }
-keep class com.onyx.android.sdk.device.** { *; }
-keep class org.lsposed.hiddenapibypass.** { *; }
-dontwarn com.onyx.android.sdk.**
-dontwarn android.onyx.**
-dontwarn com.alibaba.fastjson2.**
-dontwarn org.lsposed.hiddenapibypass.**
