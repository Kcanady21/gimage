# SPDX-License-Identifier: GPL-3.0-or-later
{
  description = "Gimage, a GTK image viewer based on GNOME Loupe";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs = { self, nixpkgs, ... }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      inherit (pkgs) lib;

      # Follows nixpkgs' pkgs/by-name/lo/loupe/package.nix at the 26.11 pin:
      # meson calls cargo, cargo's vendor tree is patched for glycin's
      # sandbox, and the glycin loaders are wrapped into XDG_DATA_DIRS.
      gimage = pkgs.stdenv.mkDerivation (finalAttrs: {
        pname = "gimage";
        version = "0.1.1";

        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [
            ./meson.build
            ./meson_options.txt
            ./Cargo.toml
            ./Cargo.lock
            ./.rustfmt.toml
            ./src
            ./data
            ./po
            ./help
            ./tests
          ];
        };

        cargoDeps = pkgs.rustPlatform.fetchCargoVendor {
          inherit (finalAttrs) pname version src;
          hash = "sha256-gGiYEml0Q+cm1eXAt7rEowgOJlp8wHdKdg0ijlJhbEE=";
        };

        # nixpkgs builds with CARGO_BUILD_TARGET, so cargo writes the binary
        # under a target triple that meson's copy step must also name.
        postPatch = ''
          substituteInPlace src/meson.build --replace-fail \
            "'src' / rust_target / meson.project_name()," \
            "'src' / '${pkgs.stdenv.hostPlatform.rust.cargoShortTarget}' / rust_target / meson.project_name(),"
        '';

        nativeBuildInputs = [
          pkgs.cargo
          pkgs.desktop-file-utils
          pkgs.itstool
          pkgs.libglycin.patchVendorHook
          pkgs.meson
          pkgs.ninja
          pkgs.pkg-config
          pkgs.rustc
          pkgs.rustPlatform.cargoSetupHook
          pkgs.wrapGAppsHook4
        ];

        buildInputs = [
          pkgs.libglycin.setupHook
          pkgs.glycin-loaders
          pkgs.gtk4
          pkgs.libadwaita
          pkgs.libgweather
          pkgs.libseccomp
        ];

        # For the same target-dir reason as nixpkgs' loupe.
        env.CARGO_BUILD_TARGET = pkgs.stdenv.hostPlatform.rust.rustcTargetSpec;

        doCheck = false;

        meta = {
          description = "GTK image viewer based on GNOME Loupe";
          homepage = "https://github.com/Kcanady21/gimage";
          license = lib.licenses.gpl3Plus;
          mainProgram = "gimage";
          platforms = lib.platforms.linux;
        };
      });
    in
    {
      packages.${system} = {
        inherit gimage;
        default = gimage;
      };
      checks.${system} = {
        inherit gimage;

        # The marked-save pipeline against the Nix build's glycin loaders.
        # It makes its fixtures with Python/Pillow and libheif, so the HEIC
        # case runs only where that encoder is available.
        markupPipeline = gimage.overrideAttrs (finalAttrs: previousAttrs: {
          pname = "gimage-markup-pipeline";
          nativeCheckInputs = [
            pkgs.bubblewrap
            pkgs.libheif
            (pkgs.python3.withPackages (ps: [ ps.pillow ]))
          ];
          buildPhase = "cargo test --test markup_pipeline --no-run";
          doCheck = true;
          checkPhase = ''
            export LD_LIBRARY_PATH=${lib.makeLibraryPath [ pkgs.libheif ]}
            export XDG_DATA_DIRS=${pkgs.glycin-loaders}/share:''${XDG_DATA_DIRS:-/usr/share}
            cargo test --test markup_pipeline -- --nocapture
          '';
          installPhase = "mkdir -p $out";
        });
      };

      nixosModules.default = import ./nix/gimage.nix { inherit gimage; };
    };
}
