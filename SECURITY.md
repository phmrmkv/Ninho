# Security Policy

## Reporting a vulnerability

Please **do not** open a public issue for a security problem.

Report it privately with GitHub's private vulnerability reporting: open the
[Security tab](https://github.com/phmrmkv/Ninho/security) of the repository and choose
**Report a vulnerability**. If that button is missing, open a normal issue that only says you need to report a
security problem, without any details, and the maintainer will arrange a private channel.

Please include:

- the Ninho version, whether it is the x64 or x86 build, and your Windows version;
- what you found and the steps to reproduce it;
- the impact you think it has.

## What is in scope

- Ninho itself: the app, its command line and MCP server, how it writes configuration, the hosts file and
  certificates, how it downloads and verifies files, and its release files.
- The local certificate authority and `.test` HTTPS handling.
- The release pipeline, code signing workflow, digital signatures and the hashes published in `SHA256SUMS.txt`.

## Release integrity and code signing

- **Public CI builds only:** official release binaries (`Ninho-x64.exe`, `Ninho-x86.exe`, and Linux/macOS previews) are
  built exclusively on GitHub-hosted runners from tagged commits via
  [`.github/workflows/release.yml`](.github/workflows/release.yml). Release binaries are never built or signed on a
  developer's personal machine.
- **Code signing:** free code signing for Windows releases is provided by [SignPath.io](https://about.signpath.io),
  with a certificate by [SignPath Foundation](https://signpath.org). Every signing request requires manual approval by
  an authorized approver listed in the [Code signing policy](README.md#code-signing-policy).
- **Access controls:** accounts with commit, review, release or signing-approval permissions use multi-factor
  authentication (MFA) on both GitHub and SignPath. Contributions from external contributors require maintainer review
  before merging.
- **Verifying a download:** check the file's SHA-256 against `SHA256SUMS.txt` from the GitHub release (PowerShell:
  `Get-FileHash .\Ninho-x64.exe -Algorithm SHA256`), and for signed Windows releases verify the Authenticode signature
  (`Get-AuthenticodeSignature .\Ninho-x64.exe`). If a hash or signature does not match, do not run the file and report
  it privately using the channel above.
- **Privacy:** see the [Privacy section](README.md#privacy) in `README.md`.

## What is out of scope

- The servers Ninho downloads (Apache, PHP, MySQL, MariaDB, PostgreSQL, Node.js, Redis, Mailpit, Nginx,
  cloudflared and others) are upstream projects. Report their bugs to them; we will update the versions Ninho offers.
- Servers you start on purpose and expose to the network or the internet (for example a shared site) are your
  responsibility, though a safer default in Ninho is always welcome as a suggestion.
- Problems that need an attacker who already has administrator rights on your PC.

## What to expect

This is a volunteer project, so these are goals, not promises:

- an answer within about 7 days;
- a fix or a plan within about 30 days for confirmed problems, sooner for serious ones;
- credit in the release notes if you want it, after the fix is out.

Only the latest release gets security fixes.
