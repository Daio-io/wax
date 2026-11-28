---
title: Installation
sidebar_position: 2
---

# Install Wax

Wax is in alpha and runs on macOS and Linux. Pick one install method. Wax
downloads language packs separately when you set up or scan a repository.

## Homebrew

```bash
brew tap Daio-io/wax
brew install wax
```

## npm

```bash
npm install -g @waxhq/wax@alpha
```

## Bun

```bash
bun install -g --trust @waxhq/wax@alpha
```

Bun needs `--trust` to let the package download the Wax binary. To run Wax
without a global install, pass your command to `bunx --trust @waxhq/wax@alpha`.

## Curl

[Read the installer](https://github.com/Daio-io/wax/blob/main/scripts/install.sh)
before running it.

```bash
curl -fsSL https://raw.githubusercontent.com/Daio-io/wax/main/scripts/install.sh | bash
```

## Build from source

Use the repository's [pinned Rust toolchain](https://github.com/Daio-io/wax/blob/main/CONTRIBUTING.md#local-development).
From a checkout of Wax, run these commands and add `engine/target/release` to
your `PATH`.

```bash
cd engine
cargo build --release -p wax-cli
```

## Check the installation

```bash
wax --version
wax --help
```

[Initialize a repository](./initialize.md) to scan your app.
