# Changelog

## [0.3.0](https://github.com/denehoffman/hddm-rs/compare/v0.2.2...v0.3.0) (2026-12-08)


### ⚠ BREAKING CHANGES

* validate HDDM files before appending
* interoperate with native HDDM compression and CRC32
* bind HDDM writers to the output schema
* match native HDDM schema evolution
* preserve HDDM primitive values and validate record frames
* **codegen:** preserve missing HDDM links and list presence

### Features

* Add buffered HDDM streams and record skipping ([dbb8dfc](https://github.com/denehoffman/hddm-rs/commit/dbb8dfca0c531790aca82a2d59d015efdb9093d9))
* **io:** Add C++-compatible HDDM record seeking ([eb20ddf](https://github.com/denehoffman/hddm-rs/commit/eb20ddf39f01cc9f8bc01077ede89f058b669db3))


### Bug Fixes

* Bind HDDM writers to the output schema ([67331c1](https://github.com/denehoffman/hddm-rs/commit/67331c1b2e0318be57d3c2ffbe20667e4d461d4f))
* **ci:** Correct the native generator checksum buffer bound ([60438cc](https://github.com/denehoffman/hddm-rs/commit/60438cc239b9bd97f504ae630bdc3908c22dbcf8))
* **codegen:** Preserve missing HDDM links and list presence ([074e6fe](https://github.com/denehoffman/hddm-rs/commit/074e6fe6d9dbd5b8987cdd78af394d9b90c901b5))
* Interoperate with native HDDM compression and CRC32 ([cf0568a](https://github.com/denehoffman/hddm-rs/commit/cf0568a90d5db83885c3607381f1635d45c62e0b))
* Match native HDDM schema evolution ([828d843](https://github.com/denehoffman/hddm-rs/commit/828d8438748d0f361a90cacabcc235c037908a04))
* Normalize HDDM headers for upstream readers ([42e7463](https://github.com/denehoffman/hddm-rs/commit/42e7463b20dd3e43d00957e88555032d9d07aedb))
* Preserve HDDM primitive values and validate record frames ([aac75b2](https://github.com/denehoffman/hddm-rs/commit/aac75b26cf7c1cdf068eaac2c541235160a11bb2))
* Preserve plain HDDM output when compression is unchanged ([ef6b7a7](https://github.com/denehoffman/hddm-rs/commit/ef6b7a7b3636dd127ca62ffe54df0eeb4590baab))
* Validate HDDM files before appending ([fc8e136](https://github.com/denehoffman/hddm-rs/commit/fc8e13615dff10e0cd08a66a512fb797b71aca1d))


### Performance Improvements

* **io:** Accelerate HDDM record encoding and compression ([9172169](https://github.com/denehoffman/hddm-rs/commit/91721699469dde8cfd730964b9ae3522a8c71eb8))


### Miscellaneous Chores

* **release:** Prepare HDDM 0.3.0 candidate ([1213d7c](https://github.com/denehoffman/hddm-rs/commit/1213d7cbecbdad328c28d64587cbfd364a929029))

## [0.2.2](https://github.com/denehoffman/hddm-rs/compare/v0.2.1...v0.2.2) (2026-12-02)


### Features

* **hddm:** Accelerate record I/O and benchmark native bindings ([fbe5f5d](https://github.com/denehoffman/hddm-rs/commit/fbe5f5d90af9393276b91a77214e56e640bff9f3))

## [0.2.1](https://github.com/denehoffman/hddm-rs/compare/v0.2.0...v0.2.1) (2026-04-30)


### Bug Fixes

* Clippy lints ([50001ce](https://github.com/denehoffman/hddm-rs/commit/50001ce9066e4192c718259279df4166dbb58553))
* Remove xml header from binaries and set default compression to none ([cba8156](https://github.com/denehoffman/hddm-rs/commit/cba81562dbb46a6ba9e025193869516b751d5410))

## [0.2.0](https://github.com/denehoffman/hddm-rs/compare/v0.1.2...v0.2.0) (2026-04-29)


### ⚠ BREAKING CHANGES

* revise create/open interface, add append (unchecked)

### Features

* Revise create/open interface, add append (unchecked) ([73cbd38](https://github.com/denehoffman/hddm-rs/commit/73cbd38c557a273e6083fd0434a12ac6d66fe58b))

## [0.1.2](https://github.com/denehoffman/hddm-rs/compare/v0.1.1...v0.1.2) (2026-04-28)


### Bug Fixes

* Remove dependence on gluex_core::Particle, fix some parsing errors ([3fb09b9](https://github.com/denehoffman/hddm-rs/commit/3fb09b916b919537f98dc10c582a90549d435706))

## [0.1.1](https://github.com/denehoffman/hddm-rs/compare/v0.1.0...v0.1.1) (2026-04-26)


### Features

* Add bzip2 compression ([b47c83c](https://github.com/denehoffman/hddm-rs/commit/b47c83cc4c2d61b1da8a9084ad1cbb9de2c3ba89))
* Add demo, modify entrypoint functions in codegen, and use correct bzip2 compression level ([27b93fb](https://github.com/denehoffman/hddm-rs/commit/27b93fbff5a25db0cf6bd86fdec7f2f1994e6107))
* Add zlib compression ([051e52c](https://github.com/denehoffman/hddm-rs/commit/051e52c2e7869bd69e3ef95fd113ed9eb2eed975))
* First commit ([be22ce3](https://github.com/denehoffman/hddm-rs/commit/be22ce3d65bfb7462b8c19491397172bf9fefd22))
* Prepare repo for release ([2fdca42](https://github.com/denehoffman/hddm-rs/commit/2fdca4254d577e629865df1c0df54dec7fdb249a))
* Pretty-print the model text in codegen ([15608b6](https://github.com/denehoffman/hddm-rs/commit/15608b6b8a5357285c9f05e57426d5c8917dcac6))
* Properly handle required/optional links ([d258073](https://github.com/denehoffman/hddm-rs/commit/d258073e62b1b7c5c9aaa7b891914c322f9e14d0))


### Bug Fixes

* Use separate test filenames ([56710cf](https://github.com/denehoffman/hddm-rs/commit/56710cfe15e310129298c71639a876b0106a1624))
