# Release shrinking: keep the app's own classes (small app, avoids reflection surprises) and silence optional-library warnings.
-keep class com.wulfify.mobile.** { *; }
-dontwarn org.bouncycastle.**
-dontwarn org.conscrypt.**
-dontwarn org.openjsse.**
-dontwarn okhttp3.internal.platform.**
# Discord's Social SDK (optional, only when its .aar is in app/libs): called from native code.
-keep class com.discord.** { *; }
-dontwarn com.discord.**
-keepclasseswithmembernames class * { native <methods>; }
