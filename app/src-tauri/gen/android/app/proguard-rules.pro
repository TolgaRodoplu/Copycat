# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile
# Copycat: code that only the web page or Rust calls, which R8 cannot see
# being used and would otherwise strip or rename.

# The page calls these through addJavascriptInterface.
-keepclassmembers class dev.copycat.app.MainActivity$ShareBridge {
  @android.webkit.JavascriptInterface public <methods>;
}

# lib.rs calls these over JNI, by name and signature.
-keep class dev.copycat.app.JoinRequests {
  public void show*(java.lang.String, java.lang.String, java.lang.String, java.lang.String);
  public void dismiss(java.lang.String);
}
