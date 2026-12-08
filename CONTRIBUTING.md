# Contributing to cloud-smtp

cloud-smtp is the reference implementation of ECONFRI, a proposed SMTP extension for payment to receive. Contributions to the code, the design and the Internet-Draft are all welcome.

## Before you start

- **Bugs and ideas:** open an issue first, so we can agree on the approach before you write code.
- **Security problems:** don't open an issue. See [SECURITY.md](SECURITY.md).
- **The protocol:** comments on the Internet-Draft (`docs/draft-bryar-econfri-smtp.md`) are as useful as code. Open an issue labelled `draft`.
- **Design:** larger changes go through the design workspace in `docs/design/` (see its `STATUS.md`) before code.

## Making a change

1. Fork the repo and branch from `main`.
2. Build and test:
   ```sh
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```
   The Workers build for `wasm32-unknown-unknown`; CI checks that too. If you change the draft, rebuild it with `scripts/build-draft.sh` and commit the XML and text it produces (CI checks they match).
3. Keep each pull request to one change, with tests for new behaviour.
4. Open a pull request against `main`. CI must pass before it's merged.

## Sign-off (DCO)

Every commit must be signed off under the [Developer Certificate of Origin](https://developercertificate.org/), which certifies that you wrote the change or have the right to contribute it under the project's license:

```sh
git commit -s
```

This adds a `Signed-off-by:` line with your name and email.

## Secrets and private details

Never commit `.env` files, keys, tokens, wallet keys, or real mail addresses and IP addresses from your own deployment. Use `example.com` and the documentation address ranges (RFC 5737, RFC 3849) in tests and docs.

## License

By contributing, you agree that your contributions are licensed under the [Apache License 2.0](LICENSE).

## Conduct

This project follows the [Code of Conduct](CODE_OF_CONDUCT.md).
