# SBOM and Signing Design Document

## Overview

This document describes the supply chain security practices for the SweepRoute Node project, including Software Bill of Materials (SBOM) generation, artifact signing, and secure update verification.

**Testnet Only**: This document applies to testnet environments only. Mainnet deployment requires additional security reviews and controls.

## 1. SBOM Generation

### 1.1 Tooling

**Primary SBOM Generator**: Syft (by Anchore)

- **Version**: 1.18.0 (pinned in CI)
- **Format**: SPDX JSON and CycloneDX JSON
- **Scope**: Complete dependency tree including transitive dependencies
- **Trigger**: On every successful release build

**Alternative Scanner**: Trivy (for vulnerability scanning)

- **Version**: 0.53.0 (pinned in CI)
- **Integration**: Used for vulnerability detection in CI gates

### 1.2 SBOM Contents

The SBOM includes:

1. **Top-level package information**:
   - Name: `sweeproute-node`
   - Version: From `Cargo.toml`
   - License: `LicenseRef-Proprietary`
   - Authors and maintainers

2. **Direct dependencies**:
   - All dependencies listed in `Cargo.toml` and `Cargo.lock`
   - Exact versions with checksums
   - License information
   - Source repository URLs

3. **Transitive dependencies**:
   - Complete dependency tree
   - Build dependencies
   - Dev dependencies (separate section)

4. **Metadata**:
   - Build timestamp (ISO 8601)
   - Commit SHA
   - Rust toolchain version
   - Target triple (e.g., x86_64-unknown-linux-gnu)
   - Build profile (release/dev)

### 1.3 SBOM Generation Process

```bash
# Generate SPDX format
syft packages /target/release/sweeproute-node \
  --output spdx-json \
  --file sbom.spdx.json \
  --platform linux/amd64

# Generate CycloneDX format (for tool interoperability)
syft packages /target/release/sweeproute-node \
  --output cyclonedx-json \
  --file sbom.cyclonedx.json \
  --platform linux/amd64
```

### 1.4 SBOM Verification

The SBOM is verified to ensure it matches the actual binary:

1. Checksum comparison between SBOM-listed hashes and actual file hashes
2. License compliance verification using `cargo-deny`
3. Known vulnerability scanning using `Trivy` or `Grype`

### 1.5 SBOM Storage

- **Location**: Published to GitHub releases as release assets
- **Format**: SPDX JSON and CycloneDX JSON
- **Retention**: Permanent (kept with each release tag)
- **Indexing**: Release notes include SBOM filenames

## 2. Artifact Signing

### 2.1 Keyless Signing with OIDC

**Signing Tool**: Cosign

- **Version**: 2.4.1 (pinned in CI)
- **Type**: Keyless signing using GitHub Actions OIDC identity
- **Certificate**: Automatically generated per signing operation
- **No long-term secrets**: No private keys stored or managed

### 2.2 Artifacts Signed

1. **Binary artifacts**:
   - `sweeproute-node` Linux x86_64 binary
   - Container images (if applicable)

2. **SBOM files**:
   - `sbom.spdx.json`
   - `sbom.cyclonedx.json`

3. **Release metadata**:
   - Release manifest (JSON)

### 2.3 Signing Process

```bash
# Sign the binary
COSIGN_EXPERIMENTAL=1 cosign sign \
  --yes \
  a="${GITHUB_REPOSITORY_OWNER}-${GITHUB_REPOSITORY_NAME}:${VERSION}" \
  ./target/release/sweeproute-node

# Sign SBOM files
COSIGN_EXPERIMENTAL=1 cosign sign-blob \
  --yes \
  --output-certificate sbom.spdx.json.crt \
  --output-signature sbom.spdx.json.sig \
  sbom.spdx.json

COSIGN_EXPERIMENTAL=1 cosign sign-blob \
  --yes \
  --output-certificate sbom.cyclonedx.json.crt \
  --output-signature sbom.cyclonedx.json.sig \
  sbom.cyclonedx.json
```

### 2.4 Signature Verification

Users and operators verify signatures using:

```bash
# Verify binary signature
cosign verify \
  a="${GITHUB_REPOSITORY_OWNER}-${GITHUB_REPOSITORY_NAME}:${VERSION}" \
  --certificate-identity-regexp "^https://github\\.com/${GITHUB_REPOSITORY}/.*$" \
  --certificate-oidc-issuer "https://token.actions.githubusercontent.com"

# Verify SBOM signature
cosign verify-blob \
  --certificate sbom.spdx.json.crt \
  --signature sbom.spdx.json.sig \
  sbom.spdx.json
```

### 2.5 Trust Model

- **Issuer**: GitHub Actions OIDC token issuer (`https://token.actions.githubusercontent.com`)
- **Subject**: GitHub Actions workflow identity
- **Repository**: Must match the expected repository (`sohail-adnan/sweeproute-node`)
- **Workflow**: Must be from a trusted workflow (release pipeline)

## 3. Secure Update Check

### 3.1 Update Manifest

**Feature Flag**: `secure-update` (default: OFF)

The secure update check feature is **disabled by default** and must be explicitly enabled.

When enabled, the node polls a signed update manifest from the official release channel.

### 3.2 Manifest Structure

```json
{
  "version": "0.1.0",
  "releaseDate": "2026-12-28T12:00:00Z",
  "sha256": "abcdef1234567890...",
  "size": 12345678,
  "url": "https://github.com/sohail-adnan/sweeproute-node/releases/download/v0.1.0/sweeproute-node",
  "minVersion": "0.1.0",
  "signature": "-----BEGIN CERTIFICATE-----\n...",
  "signatureData": "base64-encoded-signature"
}
```

### 3.3 Update Check Process

1. **Polling interval**: Every 24 hours (configurable)
2. **Fetch manifest**: Download from official releases
3. **Verify signature**:
   - Extract certificate from manifest
   - Verify certificate chain to GitHub OIDC issuer
   - Verify signature against manifest content
4. **Check version**: Compare with current version
5. **Verify downgrade protection**: New version >= current version
6. **Notify operator**: Display update availability via logs and CLI
7. **No auto-update**: Never auto-update without explicit operator command

### 3.4 Update Verification Flow

```
┌─────────────────┐
│  Node Startup   │
└────────┬────────┘
         │
         ▼
┌─────────────────────┐
│ Feature Check:      │
│ secure-update ON?   │
└────────┬────────────┘
         │ Yes
         ▼
┌─────────────────────┐
│ Fetch Manifest      │
│ from GitHub Releases│
└────────┬────────────┘
         │
         ▼
┌─────────────────────┐
│ Verify Signature    │
│ (OIDC Certificate) │
└────────┬────────────┘
         │ Valid?
         ├─── No ───► Log Error, Skip
         │
         ▼ Yes
┌─────────────────────┐
│ Verify Checksum     │
│ (SHA256)            │
└────────┬────────────┘
         │ Matches?
         ├─── No ───► Log Tamper, Reject
         │
         ▼ Yes
┌─────────────────────┐
│ Check Version       │
│ (No Downgrade)      │
└────────┬────────────┘
         │ Newer?
         ├─── No ───► Log Up-to-Date
         │
         ▼ Yes
┌─────────────────────┐
│ Notify Operator     │
│ (Logs + CLI)        │
└─────────────────────┘
```

### 3.5 Security Guarantees

1. **No auto-update**: Updates require explicit operator approval
2. **Downgrade protection**: Refuses versions older than current
3. **Signature verification**: Verifies manifest authenticity via OIDC
4. **Checksum verification**: Ensures binary integrity
5. **Offline safety**: Gracefully degrades if offline (silent skip)
6. **No secrets**: No API keys or tokens required

### 3.6 Update Command (when enabled)

```bash
# Operator explicitly requests update
sweeproute-node update \
  --manifest-url https://github.com/.../manifest.json \
  --verify-signature \
  --verify-checksum
```

The update command will:

1. Re-verify manifest signature and checksum
2. Check version (no downgrade)
3. Download binary to temporary location
4. Verify downloaded binary checksum
5. Update the binary
6. Require restart to apply

## 4. CI Integration

### 4.1 Build-Time Security Checks

1. **cargo-deny** (v0.14.3):
   - License compliance check
   - Advisory database check
   - Ban specific crates
   - Source verification

2. **cargo-vet** (v0.10.0):
   - Third-party crate audits
   - Code review records
   - Trust on first use (TOFU) for new crates

3. **cargo-audit** (v0.20.0):
   - Known vulnerability scanning
   - RustSec advisory database
   - Deny warnings as failure

### 4.2 Release-Time Artifacts

On release:

1. Build release binary with `--release`
2. Generate SBOM using Syft
3. Scan for vulnerabilities using Trivy (severity gate: HIGH and CRITICAL)
4. Sign all artifacts using Cosign (OIDC keyless)
5. Upload to GitHub Releases
6. Generate update manifest with signature

### 4.3 Severity Gates

**Vulnerability Severity Levels** (per CVSS):

- **CRITICAL** (9.0-10.0): Must be fixed before release
- **HIGH** (7.0-8.9): Must be fixed before release
- **MEDIUM** (4.0-6.9): Logged for review
- **LOW** (0.1-3.9): Logged for review
- **NONE** (0.0): No action

**Gate Configuration**:

```yaml
# Trivy configuration
severity:
  - CRITICAL
  - HIGH
fail-on-severity: CRITICAL
ignore-unfixed: false
```

## 5. Supply Chain Transparency

### 5.1 Dependency Metadata

All dependencies are recorded with:

- Exact version number
- License information
- Source repository
- Maintenance status
- Security audit status

### 5.2 Third-Party Reviews

The `audit.toml` file records:

- Auditor names and dates
- Audit criteria (safe-to-deploy, safe-to-run, etc.)
- Version ranges reviewed
- Notes on exceptions or concerns

### 5.3 Provenance Tracking

Each release includes:

- Git commit SHA
- CI workflow run ID
- Build timestamps
- Toolchain versions
- Dependency lockfile (Cargo.lock)

## 6. Incident Response

### 6.1 Vulnerability Disclosure

If a vulnerability is discovered in a dependency:

1. Check `audit.toml` for review status
2. Verify vulnerability affects our usage
3. Review upstream fix and backport if needed
4. Update dependency in next release
5. Regenerate SBOM and sign new artifacts
6. Release security advisory

### 6.2 Compromise Response

If a compromise is suspected:

1. Revoke all signatures from compromised CI session
2. Issue security advisory
3. Patch vulnerability
4. Rotate signing keys (if key-based)
5. Release new version
6. Verify all prior releases

## 7. Future Enhancements

### 7.1 Planned Improvements

1. **Reproducible builds**: Ensure binary determinism across builds
2. **SBOM ingestion**: Consume and verify upstream project SBOMs
3. **Automated dependency updates**: Secure automated PR flow
4. **Container signing**: Extend Cosign signing to container images
5. **Multi-platform signing**: Support multiple target architectures

### 7.2 External Integration Points

- **CVE database**: Real-time vulnerability monitoring
- **GitHub Dependabot**: Automated dependency updates
- **OSSF Scorecard**: Supply chain best practices scoring
- **Sigstore**: Public keyless signing infrastructure

## 8. References

- [SBOM specification (SPDX)](https://spdx.github.io/spdx-spec/)
- [CycloneDX specification](https://cyclonedx.org/specification/)
- [Cosign documentation](https://docs.sigstore.dev/cosign/)
- [Syft documentation](https://github.com/anchore/syft)
- [Trivy documentation](https://aquasecurity.github.io/trivy/)
- [GitHub Actions OIDC](https://docs.github.com/en/actions/deployment/security-hardening-your-deployments/about-security-hardening-with-openid-connect)

## Appendix A: Example SBOM (Excerpt)

```json
{
  "spdxVersion": "SPDX-2.3",
  "dataLicense": "CC0-1.0",
  "SPDXID": "SPDXRef-DOCUMENT",
  "name": "sweeproute-node",
  "documentNamespace": "https://github.com/sohail-adnan/sweeproute-node/releases/download/v0.1.0/sbom",
  "creationInfo": {
    "created": "2026-12-28T12:00:00Z",
    "creators": ["Tool: syft-1.18.0"]
  },
  "packages": [
    {
      "SPDXID": "SPDXRef-Package-sweeproute-node",
      "name": "sweeproute-node",
      "versionInfo": "0.1.0",
      "licenseConcluded": "LicenseRef-Proprietary",
      "checksums": [
        {
          "algorithm": "SHA256",
          "checksumValue": "abc123..."
        }
      ]
    }
  ]
}
```

## Appendix B: Example Update Manifest

```json
{
  "schemaVersion": "1.0",
  "version": "0.1.0",
  "releaseDate": "2026-12-28T12:00:00Z",
  "artifacts": [
    {
      "name": "sweeproute-node",
      "platform": "linux-amd64",
      "sha256": "abc123...",
      "size": 12345678,
      "url": "https://github.com/sohail-adnan/sweeproute-node/releases/download/v0.1.0/sweeproute-node-linux-amd64"
    }
  ],
  "signature": {
    "certificate": "-----BEGIN CERTIFICATE-----\n...",
    "signatureData": "base64-encoded-signature",
    "issuer": "https://token.actions.githubusercontent.com"
  }
}
```
