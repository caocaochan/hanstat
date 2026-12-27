# JNA (used by UniFFI Kotlin bindings to call libhanstat_android_reader.so)
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { *; }
-keepclasseswithmembernames class * extends com.sun.jna.** { *; }
-dontwarn com.sun.jna.**

# UniFFI generated JNA native library interfaces and structs
-keep class io.github.caocaochan.hanstat.readerbridge.** { *; }

# Kiwi's JNI code reads and writes its Java classes' fields and methods by name.
-keep class kr.pe.bab2min.** { *; }

# Plain JNI entry points (crates/android-reader/src/typeset.rs) bind by class and method name.
-keep class io.github.caocaochan.hanstat.NativeTypeset { native <methods>; }

# Onyx/Boox SDK uses reflection against device framework classes (ereader flavor only).
-keep class com.onyx.android.sdk.** { *; }
-dontwarn com.onyx.android.sdk.**
-dontwarn android.onyx.**
-dontwarn com.alibaba.fastjson2.**
