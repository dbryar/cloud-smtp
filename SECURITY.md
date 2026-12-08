# Security policy

cloud-smtp handles mail and payments, so security reports matter to us.

## Reporting a vulnerability

Report it privately through GitHub: **Security → Report a vulnerability** on this repository ([private vulnerability reporting](https://github.com/nexustech-au/cloud-smtp/security/advisories/new)). Please don't open a public issue, discussion or pull request for it.

Include what you found, how to reproduce it, and the impact you expect. We aim to acknowledge a report within 5 working days and to agree a disclosure date with you once it's understood.

## Scope

- The Workers and libraries in this repository, and the reference agent in `tools/econfri-agent`.
- Weaknesses in the ECONFRI protocol itself (`docs/draft-bryar-econfri-smtp.md`), such as ways to make a receiver charge the wrong party or to pay for someone else's mail.

The payment rail currently runs on a test network only (Base Sepolia). No real funds are at stake in the reference deployment.

## Supported versions

Only the latest `main` is supported while the project is pre-1.0.
