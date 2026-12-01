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
        version = "51.2";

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
          ];
        };

        cargoDeps = pkgs.rustPlatform.fetchCargoVendor {
          inherit (finalAttrs) pname version src;
          hash = "sha256-W4wfoTNbWT3ikd7JjyyXKkOXMu2Ak2QYKiTECmnbil4=";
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
      checks.${system} = { inherit gimage; };
    };
}
