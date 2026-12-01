{
  description = "Plays video and audio player";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
      lib = nixpkgs.lib;

      # What script/build-ffmpeg sets `name` to: the versions and checksums
      # of what it builds, kept there alone.
      script = lib.splitString "\n" (builtins.readFile ./script/build-ffmpeg);
      pinned =
        name:
        let
          set = lib.findFirst (lib.hasPrefix "${name}=") (throw "script/build-ffmpeg sets no ${name}");
        in
        lib.removePrefix "${name}=" (set script);
      version = pinned "FFMPEG_VERSION";

      # The FFmpeg Plays links into itself, as script/build-ffmpeg builds it
      # everywhere else: static, under the LGPL, with dav1d and OpenH264,
      # from the sources it pins, put where it looks for them so it
      # downloads nothing.
      ffmpegFor =
        pkgs:
        pkgs.stdenv.mkDerivation {
          pname = "plays-ffmpeg";
          inherit version;
          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.unions [
              ./script/build-ffmpeg
              ./.cargo/config.toml
            ];
          };
          sources =
            let
              dav1d = pinned "DAV1D_VERSION";
              openh264 = pinned "OPENH264_VERSION";
              meson = pinned "MESON_VERSION";
            in
            [
              (pkgs.fetchurl {
                url = "https://ffmpeg.org/releases/ffmpeg-${version}.tar.xz";
                sha256 = pinned "FFMPEG_SHA256";
              })
              (pkgs.fetchurl {
                url = "https://downloads.videolan.org/pub/videolan/dav1d/${dav1d}/dav1d-${dav1d}.tar.xz";
                sha256 = pinned "DAV1D_SHA256";
              })
              (pkgs.fetchurl {
                url = "https://github.com/cisco/openh264/archive/refs/tags/v${openh264}.tar.gz";
                name = "openh264-${openh264}.tar.gz";
                sha256 = pinned "OPENH264_SHA256";
              })
              (pkgs.fetchurl {
                url = "https://github.com/mesonbuild/meson/releases/download/${meson}/meson-${meson}.tar.gz";
                sha256 = pinned "MESON_SHA256";
              })
            ];

          # curl only for the script to find: its sources are here already.
          nativeBuildInputs = with pkgs; [
            pkg-config
            ninja
            python3
            nasm
            curl
          ];
          buildInputs = with pkgs; [
            openssl
            zlib
            libva
            libvdpau
            libx11
          ];

          dontConfigure = true;
          buildPhase = ''
            runHook preBuild
            mkdir -p build/sources shims
            for source in $sources; do
              cp "$source" "build/sources/$(stripHash "$source")"
            done
            # The script runs as many jobs as getconf says, which isn't
            # here: as many as Nix gives.
            printf '#!${pkgs.runtimeShell}\necho %s\n' "$NIX_BUILD_CORES" > shims/getconf
            chmod +x shims/getconf
            PATH=$PWD/shims:$PATH bash script/build-ffmpeg
            runHook postBuild
          '';
          installPhase = ''
            runHook preInstall
            cp -r build/ffmpeg-${version} $out
            runHook postInstall
          '';
        };
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
          ffmpeg = ffmpegFor pkgs;
        in
        {
          inherit ffmpeg;

          default = pkgs.rustPlatform.buildRustPackage {
            pname = "plays";
            version = "0.3.0";
            src = self;
            cargoLock.lockFile = ./Cargo.lock;

            nativeBuildInputs = with pkgs; [
              pkg-config
              rustPlatform.bindgenHook
              makeWrapper
            ];

            # ffmpeg-link links its static libraries, and what they need, as
            # their pkg-config files say.
            FFMPEG_DIR = "${ffmpeg}";

            # another_users_folder_isnt_used expects PermissionDenied on /usr,
            # which doesn't exist in the sandbox.
            doCheck = false;

            nativeCheckInputs = with pkgs; [
              ffmpeg_9
              bash
              zsh
            ];

            buildInputs = with pkgs; [
              libva
              libvdpau
              alsa-lib
              fontconfig
              freetype
              libxkbcommon
              wayland
              wayland-protocols
              libx11
              libxcb
              libxcursor
              libxi
              vulkan-loader
              vulkan-headers
              openssl
              zlib
              zstd
              libgit2
            ];

            # gpui loads libwayland-client.so and libvulkan.so via dlopen at
            # runtime, bypassing RPATH. Wrap the binary so they are findable.
            postInstall = with pkgs; ''
              wrapProgram $out/bin/plays \
                --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [
                  wayland
                  libxkbcommon
                  vulkan-loader
                  libGL
                ]}
            '';

            meta = with pkgs.lib; {
              description = "A video and audio player for macOS and Linux";
              license = licenses.mit;
              platforms = [
                "x86_64-linux"
                "aarch64-linux"
              ];
            };
          };
        }
      );

      apps = forAllSystems (system: {
        default = {
          type = "app";
          program = "${self.packages.${system}.default}/bin/plays";
        };
      });

      # A NixOS machine to work on Plays from a Mac over SSH (nix/dev-machine.nix).
      nixosModules.dev-machine = import ./nix/dev-machine.nix;

      # Development shell using the project's own static FFmpeg build.
      # Run script/build-ffmpeg once, then cargo run --release.
      devShells = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              pkg-config
              rustPlatform.bindgenHook
              clang
              nasm
              ninja
              python3
              curl
              libva
              libvdpau
              alsa-lib
              fontconfig
              freetype
              libxkbcommon
              wayland
              wayland-protocols
              libx11
              libxcb
              libxcursor
              libxi
              vulkan-loader
              vulkan-headers
              openssl
              zlib
              zstd
            ];
            # What gpui opens at run time, as the package's wrapper finds it.
            LD_LIBRARY_PATH = lib.makeLibraryPath (
              with pkgs;
              [
                wayland
                libxkbcommon
                vulkan-loader
                libGL
              ]
            );
          };
        }
      );
    };
}
