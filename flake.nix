{
  description = "Verzäll dev shell";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs = { nixpkgs, ... }:
    let
      systems = [ "aarch64-darwin" "x86_64-darwin" ];
      forAll = f: nixpkgs.lib.genAttrs systems (s: f nixpkgs.legacyPackages.${s});
    in {
      # NoCC: llama.cpp, whisper.cpp and CoreML build with Xcode's clang and SDK, not a Nix one.
      devShells = forAll (pkgs: {
        default = pkgs.mkShellNoCC { packages = [ pkgs.cmake ]; };
      });
    };
}
