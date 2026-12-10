{
  description = "Chaldea Helper Discord bot: dev shell, package and NixOS module";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      forAllSystems = f:
        lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (system: f nixpkgs.legacyPackages.${system});

      cargoToml = lib.importTOML ./Cargo.toml;

      package = pkgs: pkgs.rustPlatform.buildRustPackage {
        pname = cargoToml.package.name;
        inherit (cargoToml.package) version;
        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ];
        };
        cargoLock.lockFile = ./Cargo.lock;
        nativeBuildInputs = [ pkgs.pkg-config ];
        buildInputs = [ pkgs.openssl ];
        meta = {
          inherit (cargoToml.package) description;
          mainProgram = cargoToml.package.name;
        };
      };
    in
    {
      packages = forAllSystems (pkgs: {
        default = package pkgs;
        # Cross-builds for the Raspberry Pi targets: `nix build .#aarch64` / `.#armv7`
        aarch64 = package pkgs.pkgsCross.aarch64-multiplatform;
        armv7 = package pkgs.pkgsCross.armv7l-hf-multiplatform;
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ (package pkgs) ];
          packages = with pkgs; [ cargo rustc clippy rustfmt rust-analyzer ];
          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
        };
      });

      checks = forAllSystems (pkgs: { default = package pkgs; });

      nixosModules.default = { config, lib, pkgs, ... }:
        let cfg = config.services.chaldea-helper;
        in {
          options.services.chaldea-helper = {
            enable = lib.mkEnableOption "the Chaldea Helper Discord bot";
            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
              defaultText = lib.literalExpression "chaldea-helper.packages.\${system}.default";
              description = "Package providing the bot binary.";
            };
            environmentFile = lib.mkOption {
              type = lib.types.str;
              example = "/etc/chaldea-helper.env";
              description = ''
                File with DISCORD_TOKEN and any other variables from .env.example.
                A string, not a path, so the secret is not copied into the Nix store.
              '';
            };
            settings = lib.mkOption {
              type = lib.types.attrsOf lib.types.str;
              default = { };
              example = { CHECK_INTERVAL_HOURS = "1"; };
              description = "Non-secret environment variables. The environment file wins over these.";
            };
          };

          config = lib.mkIf cfg.enable {
            systemd.services.chaldea-helper = {
              description = "Chaldea Helper Discord bot";
              wantedBy = [ "multi-user.target" ];
              wants = [ "network-online.target" ];
              after = [ "network-online.target" ];
              environment = { STATE_PATH = "/var/lib/chaldea-helper/state.json"; } // cfg.settings;
              serviceConfig = {
                ExecStart = lib.getExe cfg.package;
                EnvironmentFile = cfg.environmentFile;
                DynamicUser = true;
                StateDirectory = "chaldea-helper";
                WorkingDirectory = "/var/lib/chaldea-helper";
                Restart = "always";
                RestartSec = 10;
              };
            };
          };
        };
    };
}
