{
  description = "Copycat development shells";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";
    # nixpkgs' rustc has no Android standard libraries; this one takes targets.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
        config = {
          allowUnfree = true; # the Android SDK
          android_sdk.accept_license = true;
        };
      };

      rust =
        targets:
        pkgs.rust-bin.stable.latest.default.override {
          inherit targets;
          extensions = [
            "clippy"
            "rust-src"
            "rustfmt"
          ];
        };

      desktopLibs = with pkgs; [
        glib-networking
        gtk3
        libayatana-appindicator
        librsvg
        libsoup_3
        openssl
        webkitgtk_4_1
        xdotool
      ];

      desktopTools = with pkgs; [
        nodejs_22
        pkg-config
      ];

      desktopEnv = ''
        # Rust stores source paths in the binary; keep the builder's home folder out.
        export RUSTFLAGS="--remap-path-prefix=$HOME=/build''${RUSTFLAGS:+ $RUSTFLAGS}"
        # The tray library is dlopen'd at runtime, so linking alone can't find it.
        export LD_LIBRARY_PATH=${pkgs.lib.makeLibraryPath [ pkgs.libayatana-appindicator ]}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}
        export GIO_EXTRA_MODULES=${pkgs.glib-networking}/lib/gio/modules
        export XDG_DATA_DIRS=${pkgs.gsettings-desktop-schemas}/share/gsettings-schemas/${pkgs.gsettings-desktop-schemas.name}:${pkgs.gtk3}/share/gsettings-schemas/${pkgs.gtk3.name}:$XDG_DATA_DIRS
      '';

      android = pkgs.androidenv.composeAndroidPackages {
        platformVersions = [
          "36" # the tauri-android library
          "37.0" # the app itself
        ];
        buildToolsVersions = [ "36.0.0" ]; # what AGP 9.3 asks for; the store is read-only, so it cannot fetch its own
        includeNDK = true;
      };
      sdk = "${android.androidsdk}/libexec/android-sdk";
    in
    {
      devShells.${system} = {
        default = pkgs.mkShell {
          packages = desktopTools ++ desktopLibs ++ [ (rust [ ]) ];
          shellHook = desktopEnv;
        };

        android = pkgs.mkShell {
          packages =
            desktopTools
            ++ desktopLibs
            ++ [
              (rust [
                "aarch64-linux-android"
                "armv7-linux-androideabi"
                "i686-linux-android"
                "x86_64-linux-android"
              ])
              android.androidsdk
              pkgs.jdk21
            ];
          shellHook = desktopEnv + ''
            export ANDROID_HOME=${sdk}
            export ANDROID_SDK_ROOT=${sdk}
            export NDK_HOME=${sdk}/ndk-bundle
            export JAVA_HOME=${pkgs.jdk21.home}
            # Gradle's own aapt2 comes from Maven as a generic Linux binary.
            export GRADLE_OPTS="-Dorg.gradle.project.android.aapt2FromMavenOverride=${sdk}/build-tools/36.0.0/aapt2"
          '';
        };

        # The Windows installer, cross-built from Linux (Tauri's NSIS route):
        #   npm run tauri build -- --runner cargo-xwin --target x86_64-pc-windows-msvc
        # cargo-xwin downloads Microsoft's CRT and Windows SDK on first use, under
        # Microsoft's license terms.
        windows = pkgs.mkShell {
          # desktopLibs: the Tauri CLI looks for Linux's appindicator even when
          # bundling for Windows, and panics without it.
          packages = desktopTools ++ desktopLibs ++ [
            (rust [ "x86_64-pc-windows-msvc" ])
            pkgs.cargo-xwin
            pkgs.nsis
            pkgs.llvmPackages.clang-unwrapped # clang-cl
            pkgs.llvmPackages.lld # lld-link
            pkgs.llvmPackages.llvm # llvm-rc, llvm-lib
          ];
          shellHook = desktopEnv;
        };
      };
    };
}
