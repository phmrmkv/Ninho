# winget manifest for Ninho

Package identifier: `Phmrmkv.Ninho`. Ninho ships as a single portable exe, so the installer type is `portable`
and winget adds the `ninho` command to the PATH.

The manifests use winget schema `1.28.0` and include `PrivacyUrl: https://github.com/phmrmkv/Ninho#privacy` as
required by `microsoft/winget-pkgs`.

Files:

- `Phmrmkv.Ninho.yaml` (version)
- `Phmrmkv.Ninho.locale.en-US.yaml` (name, description, tags, license, privacy URL)
- `Phmrmkv.Ninho.installer.yaml` (x64 and x86 download links and hashes)

## Fill in a release

1. Open the release page and download `SHA256SUMS.txt`. It has one line per file:
   `<hash>  Ninho-x64.exe` and `<hash>  Ninho-x86.exe`. (The "Packaging hashes" workflow also prints them in its
   job summary.)
2. In `Phmrmkv.Ninho.installer.yaml`, update `InstallerUrl`, `InstallerSha256` (for `x64` and `x86`) and
   `ReleaseDate` (`YYYY-MM-DD`). winget accepts the hash in upper case or lower case.
3. Update `PackageVersion` in all three files and `ReleaseNotesUrl` in `Phmrmkv.Ninho.locale.en-US.yaml`.
   Keep `ManifestVersion: 1.28.0` (with matching `$schema` headers) and `PrivacyUrl: https://github.com/phmrmkv/Ninho#privacy`.
4. Test it (copy only the `*.yaml` files to a temporary folder first, because `winget` tries to parse every file in
   the directory, including this `README.md`):

   ```powershell
   $tmp = Join-Path $env:TEMP "ninho-winget-validate"
   Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmp
   New-Item -ItemType Directory -Force -Path $tmp | Out-Null
   Copy-Item packaging\winget\*.yaml $tmp
   winget validate --manifest $tmp
   winget settings --enable LocalManifestFiles
   winget install --manifest $tmp
   ninho status
   ```

## Submit to microsoft/winget-pkgs

First submission (the manifests go under `manifests/p/Phmrmkv/Ninho/<version>/`):

```powershell
winget install Microsoft.WingetCreate
wingetcreate submit packaging\winget
```

Later releases are simpler: `wingetcreate update` downloads both exes, computes the hashes and opens the pull request
for you (it needs a GitHub token the first time, `wingetcreate token --store`):

```powershell
wingetcreate update Phmrmkv.Ninho --version 0.7.0 `
  --urls https://github.com/phmrmkv/Ninho/releases/download/v0.7.0/Ninho-x64.exe `
         https://github.com/phmrmkv/Ninho/releases/download/v0.7.0/Ninho-x86.exe `
  --submit
```

The winget-pkgs bot validates the package and a moderator approves it, usually within a few days.
