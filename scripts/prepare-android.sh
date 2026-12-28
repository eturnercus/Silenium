#!/usr/bin/env bash
# Готовит проект Android после `tauri android init`: кладёт llama.cpp внутрь APK.
# Использование: prepare-android.sh <папка со сборкой llama.cpp> <arm64-v8a|x86_64>
set -euo pipefail
src="$1"; abi="$2"
root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/gen/android/app"
dest="$app/src/main/jniLibs/$abi"
mkdir -p "$dest"
cp "$src"/libggml*.so "$src"/libllama.so "$src"/libllama-common.so "$src"/libmtmd.so \
  "$src"/libllama-server-impl.so "$src"/libllama-completion-impl.so "$dest/"
rm -f "$dest/libggml-rpc.so"
# Android распаковывает на диск только lib*.so, а запускать программы разрешает только оттуда.
for p in llama-server llama-completion; do cp "$src/$p" "$dest/lib$p.so"; done
strip="$(ls "$NDK_HOME"/toolchains/llvm/prebuilt/*/bin/llvm-strip | head -1)"
"$strip" --strip-unneeded "$dest"/libllama*.so "$dest"/libggml*.so "$dest"/libmtmd.so

gradle="$app/build.gradle.kts"
grep -q useLegacyPackaging "$gradle" ||
  sed -i '0,/^android {/s//android {\n    packaging { jniLibs { useLegacyPackaging = true } }/' "$gradle"
grep -q useLegacyPackaging "$gradle"
# Окно занимает весь экран, поэтому место под системные полосы и клавиатуру отводится здесь:
# старые WebView не сообщают странице об этих отступах.
activity="$(find "$app/src/main/java" -name MainActivity.kt)"
cat > "$activity" <<'KOTLIN'
package com.silenium.mobile

import android.graphics.Color
import android.os.Bundle
import android.view.View
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    val bars = SystemBarStyle.dark(Color.TRANSPARENT)
    enableEdgeToEdge(bars, bars)
    super.onCreate(savedInstanceState)
    val content = findViewById<View>(android.R.id.content)
    content.setBackgroundColor(Color.BLACK)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val types = WindowInsetsCompat.Type.systemBars() or
        WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime()
      val i = insets.getInsets(types)
      view.setPadding(i.left, i.top, i.right, i.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }
}
KOTLIN

# Для телефона нужна только библиотека; список с rlib несовместим с LTO.
sed -i 's/^crate-type = .*/crate-type = ["cdylib"]/' "$root/src-tauri/Cargo.toml"
du -sh "$dest"
