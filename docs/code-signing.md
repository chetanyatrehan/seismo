# Code signing

Seismo's files are not code-signed yet. Windows SmartScreen shows "Windows protected your PC" for a new, unsigned download until enough people have run it; clicking **More info**, then **Run anyway** starts it. Signing tells Windows who published the file and that it was not changed. It does not make SmartScreen trust a new file at once: reputation still builds up over downloads, faster for a signed file.

Until Seismo is signed, each release has SHA-256 checksums, and once the repository is public, attestations that show the files were built by the release workflow from the tagged source.

## Options

Checked in December 2026. Prices and terms change; check each provider's page before deciding.

| Option | Cost | What it needs | Trade-offs |
| --- | --- | --- | --- |
| [SignPath Foundation](https://signpath.org) | Free for open source projects | An OSI-approved license, a public repository, a build that runs fully in CI from the repository, multi-factor sign-in for everyone on the project, a published code-signing policy, and the credit line "Free code signing provided by SignPath.io, certificate by SignPath Foundation" | The certificate is issued to SignPath Foundation, so Windows shows it as the publisher. Its terms exclude projects with proprietary components; Seismo's UI library, Slint, is used under its Royalty-free License, which is not an OSI license, so this must be asked about before applying. |
| [Certum Open Source Code Signing](https://shop.certum.eu/open-source-code-signing-code.html) | Tens of euros per year, depending on the package | Identity checks of the developer; the key is on a smart card or in Certum's cloud signing | Shows the developer's own name. Certificates issued from 27 February 2026 last at most 459 days, so renewal is about yearly. |
| [Azure Artifact Signing](https://azure.microsoft.com/pricing/details/artifact-signing/) (formerly Trusted Signing) | About $10 per month (Basic plan) | An Azure subscription and Microsoft's identity validation; check which countries and whether individuals are accepted | Signing runs in CI with short-lived certificates and no key to keep. A monthly cost for a free project. |
| A self-signed certificate | Free | Nothing | Windows does not trust it, so it does not help with SmartScreen at all. Not an option. |

## Recommendation

1. Release 1.0.0 unsigned, with checksums and attestations, and say so plainly on the release page and the website.
2. Once the repository is public, ask SignPath Foundation whether Slint's Royalty-free License is acceptable, and apply if it is: it is free, and signing in CI fits the release workflow.
3. If it is not, a Certum open source certificate is the cheapest way to sign under the author's own name.

The decision, and any application, is the maintainer's; this page only records the options.
