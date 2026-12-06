# JNA (used by UniFFI Kotlin bindings to call libhanstat_android_reader.so)
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { *; }
-keepclasseswithmembernames class * extends com.sun.jna.** { *; }
-dontwarn com.sun.jna.**

# UniFFI generated JNA native library interfaces and structs
-keep class io.github.caocaochan.hanstat.readerbridge.** { *; }
