# Submitting Inkdown to nixpkgs

`package.nix` is the file for [nixpkgs](https://github.com/NixOS/nixpkgs). Once Inkdown is
in nixpkgs, its update bot bumps the package for each new GitHub release, so this folder
can then be deleted.

1. Fork and clone nixpkgs, and branch from `master`.
2. Add yourself to `maintainers/maintainer-list.nix`, in alphabetical order, and commit it
   alone as `maintainers: add _6im0n`:

   ```nix
   _6im0n = {
     name = "6im0n";
     github = "6im0n";
     githubId = 46846093;
   };
   ```

3. Copy `package.nix` to `pkgs/by-name/in/inkdown/package.nix` and set `version` to the
   latest release. Build it:

   ```bash
   nix-build -A inkdown
   ```

   The first build fails with `hash mismatch … got: sha256-…`: paste that value into
   `hash`. If `cargoHash` then mismatches too (Cargo.lock changed since 0.1.7), do the
   same for it. Check `./result/bin/inkdown --version`, format the file with
   `nix-shell -p nixfmt --run "nixfmt pkgs/by-name/in/inkdown/package.nix"`, and commit
   it alone as `inkdown: init at <version>`.
4. Open the pull request against `master` and fill in its checklist.
