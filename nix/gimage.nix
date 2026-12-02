# SPDX-License-Identifier: GPL-3.0-or-later
# NixOS module for Gimage. The flake imports it with the package built from
# this repository.
{ gimage }:
{ config, lib, ... }:
let
  cfg = config.programs.gimage;
  app = "io.github.kcanady21.Gimage";

  # data/mime-types.txt is the single source of truth: meson turns it into the
  # desktop file's MimeType= line, and this module reads the same file. The
  # test in data/meson.build checks that the two agree.
  mimeList = ../data/mime-types.txt;
  mimeTypes = lib.filter (entry: entry != "" && !(lib.hasPrefix "#" entry))
    (lib.splitString "\n" (builtins.readFile mimeList));
in
{
  options.programs.gimage = {
    enable = lib.mkEnableOption "Gimage";

    package = lib.mkOption {
      type = lib.types.package;
      default = gimage;
      defaultText = "gimage.packages.x86_64-linux.default";
      description = "The Gimage package.";
    };

    defaultForMimeTypes = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Make Gimage the default application for every type in
        data/mime-types.txt. Set false to install it without changing the
        desktop's defaults.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ];

    # mkDefault, not a plain value: an explicit mapping in desktop/files.nix
    # (or another module) keeps its choice. Only unset types fall back to
    # Gimage.
    xdg.mime.defaultApplications =
      lib.mkIf cfg.defaultForMimeTypes
        (lib.genAttrs mimeTypes (_: lib.mkDefault "${app}.desktop"));
  };
}
