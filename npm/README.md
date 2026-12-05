# runtime-reliability-kit

Native Rust CLI distributed through npm. This package installs a small launcher and the matching platform binary; Rust is not required on the end user's machine.

Once published:

```bash
npm install -g @nicholas-ruest/runtime-reliability-kit
runtime-reliability-kit --help
```

Supports Node.js 22+, Linux glibc x64/arm64, macOS x64/arm64, and Windows x64. Linux binaries are built on Ubuntu 24.04 (glibc 2.39); older glibc and Alpine/musl are not supported by these npm binaries. Use the source/Cargo installation on other systems. No install-time download script or Rust compilation is used. Keep optional dependencies enabled.

[Full command reference and examples](https://github.com/nicholas-ruest/runtime-reliability-kit#readme). [Release preparation](https://github.com/nicholas-ruest/runtime-reliability-kit/blob/main/docs/publishing.md).

The launcher forwards arguments, standard streams, and exit status to the same Rust executable. It is a command-line distribution, not a JavaScript library API. Platform packages must match the launcher version exactly.
