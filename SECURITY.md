# Security

## Reporting a vulnerability

Report vulnerabilities privately through
[GitHub's private reporting](https://github.com/wrkode/k0an/security/advisories/new), not in a public issue.
Expect an acknowledgement within three working days.

## Supported versions

Security fixes go into the latest release.

## Verifying releases

Every image and chart is signed with cosign (keyless, GitHub OIDC) and carries SLSA build provenance and an SPDX
SBOM. The release notes give the exact commands. For example:

```bash
gh attestation verify oci://ghcr.io/wrkode/k0an-agent:<version> --repo wrkode/k0an
```
