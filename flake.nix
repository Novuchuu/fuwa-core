{
  description = "Shared Fuwa library: Rust sync sidecar and Linux Tauri build inputs for app flakes";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils, ... }:
    let
      # aarch64-linux can use the same outputs when evaluated on an AArch64 host (phase 2 apps).
      systems = [ "x86_64-linux" ];

      version = "0.11.3";

      lib = (import nixpkgs { system = "x86_64-linux"; }).lib;

      fuwaCoreSourceFilter = path: type:
        let
          p = toString path;
          base = baseNameOf p;
        in
          base != "node_modules"
          && base != "target"
          && base != ".git"
          && base != "result"
          && !lib.hasSuffix ".nix~" p;

      # Need a routable LAN address for `HostState::offer` (QR pairing). Nix build VMs often
      # expose only loopback; CI `cargo test` on GitHub Actions still runs these.
      nixSkippedP2pTests = [
        "a_paired_device_can_hand_over_a_signed_windows_installer"
        "a_pinned_key_that_differs_is_refused_and_strangers_cannot_sync"
        "a_wrong_code_fails_and_three_misses_end_pairing"
        "pairing_with_one_device_introduces_the_others"
        "pairs_syncs_and_swaps_files"
        "same_format_pairs_on_localhost_and_a_different_format_exchanges_nothing"
        "the_pc_saying_no_pairs_nothing"
        "the_phone_app_comes_over_in_pieces"
        "two_phones_pair_and_either_can_start_a_sync"
        "versions_are_noted_and_a_different_format_is_refused"
      ];

      tauriLinuxDeps = pkgs: with pkgs; [
        pkg-config
        openssl
        webkitgtk_4_1
        libsoup_3
        gtk3
        glib-networking
        librsvg
        wrapGAppsHook3
        libayatana-appindicator
        atk
        cairo
        gdk-pixbuf
        pango
      ];

    in
    (flake-utils.lib.eachSystem systems (system:
      let
        pkgs = import nixpkgs {
          inherit system;
          config.allowUnfree = false;
        };
        rustPlatform = pkgs.rustPlatform;

        fuwa-syncd = rustPlatform.buildRustPackage {
          pname = "fuwa-syncd";
          inherit version;
          src = ./rust;
          cargoLock.lockFile = ./rust/Cargo.lock;

          cargoBuildFlags = [ "--bin" "fuwa-syncd" ];
          doCheck = false;

          meta = {
            description = "Fuwa background sync sidecar (one quiet pass, then exit)";
            license = lib.licenses.mit;
          };
        };

        # Runs `cargo test` in the Nix sandbox (no network). In-tree unit tests use
        # localhost or fixtures only; none need a display or the public internet.
        cargo-test = rustPlatform.buildRustPackage {
          pname = "fuwa-core";
          inherit version;
          src = ./rust;
          cargoLock.lockFile = ./rust/Cargo.lock;

          doCheck = true;
          checkPhase = ''
            runHook preCheck
            cargo test -j "$NIX_BUILD_CORES" --profile release --offline --lib --bins -- \
              ${lib.concatStringsSep " " (map (t: "--skip ${t}") nixSkippedP2pTests)}
            runHook postCheck
          '';

          meta = {
            description = "fuwa-core crate tests (Linux, Nix sandbox)";
            license = lib.licenses.mit;
          };
        };
      in {
        packages = {
          inherit fuwa-syncd;
          default = fuwa-syncd;
        };

        checks = {
          inherit cargo-test;
        };

        lib = {
          inherit tauriLinuxDeps version;
          # Full repo tree for `../fuwa-core` sibling layout (sans build artifacts).
          flakeSource = builtins.filterSource fuwaCoreSourceFilter self;
        };

        devShells.default = pkgs.mkShell {
          packages = with pkgs; [
            rustc
            cargo
            rustfmt
            clippy
            nodejs_22
          ] ++ tauriLinuxDeps pkgs;

          shellHook = ''
            echo "fuwa-core dev shell (Rust, npm, Tauri Linux native deps)"
          '';
        };
      }))
    // {
      homeManagerModules.fuwa-syncd = import ./nix/modules/fuwa-syncd-user.nix;
    };
}