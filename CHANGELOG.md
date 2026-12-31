# Changelog

## [0.11.0](https://github.com/cosmicspork/workboard/compare/v0.10.2...v0.11.0) (2026-12-31)


### Features

* run Workboard as a Cloudflare Worker with separate spaces ([#56](https://github.com/cosmicspork/workboard/issues/56)) ([8808369](https://github.com/cosmicspork/workboard/commit/880836980d01e95c3db04ba1cd5f2402d21b29ca))

## [0.10.2](https://github.com/cosmicspork/workboard/compare/v0.10.1...v0.10.2) (2026-12-17)


### Bug Fixes

* **spa:** update @tracon/ui to 0.80.0 and let Dependabot keep it current ([#53](https://github.com/cosmicspork/workboard/issues/53)) ([734954b](https://github.com/cosmicspork/workboard/commit/734954b0e1fa84c167f001cc36be061761ef4998))

## [0.10.1](https://github.com/cosmicspork/workboard/compare/v0.10.0...v0.10.1) (2026-12-16)


### Bug Fixes

* **spa:** disable write controls on a read copy ([#48](https://github.com/cosmicspork/workboard/issues/48)) ([21aa504](https://github.com/cosmicspork/workboard/commit/21aa5048f47728e233bd514828da3e6733ae8831))
* **spa:** drop hints and empty-state sentences that narrate the board ([#45](https://github.com/cosmicspork/workboard/issues/45)) ([511bd69](https://github.com/cosmicspork/workboard/commit/511bd69d840309c105f65062735fc96066c1a46f))
* **spa:** show Jira and Tracon sync status only while a refresh runs or fails ([#47](https://github.com/cosmicspork/workboard/issues/47)) ([f097670](https://github.com/cosmicspork/workboard/commit/f0976702e41dc716cd8544059c864a082aae4558))
* **spa:** show task chips only when they add information ([f217235](https://github.com/cosmicspork/workboard/commit/f217235fb870024128b7139e8ead1c802398488e))
* **spa:** word Jira facts and the read-copy banner for the reader, not the sync ([#44](https://github.com/cosmicspork/workboard/issues/44)) ([8c18e3f](https://github.com/cosmicspork/workboard/commit/8c18e3f8c6842db56411308f394589efc4a0f2fe))

## [0.10.0](https://github.com/cosmicspork/workboard/compare/v0.9.0...v0.10.0) (2026-12-09)


### Features

* **spa:** framed in Tracon, the views are one section nav instead of a second sidebar ([#36](https://github.com/cosmicspork/workboard/issues/36)) ([276778e](https://github.com/cosmicspork/workboard/commit/276778ee8d38bf2cbd9dba2a17cb5e5ef12b603e))

## [0.9.0](https://github.com/cosmicspork/workboard/compare/v0.8.0...v0.9.0) (2026-12-05)


### Features

* declare each tool's description and input schema in the manifest ([#30](https://github.com/cosmicspork/workboard/issues/30)) ([4182432](https://github.com/cosmicspork/workboard/commit/4182432bfa09d8bdc7cf1dccf2c40a91f5dccc75))
* replicated data for Tracon 0.69 (replica, export, read-only serve) ([#32](https://github.com/cosmicspork/workboard/issues/32)) ([b98f28f](https://github.com/cosmicspork/workboard/commit/b98f28f15721d73601d8168b17a0af1bfce6f8b3))

## [0.8.0](https://github.com/cosmicspork/workboard/compare/v0.7.0...v0.8.0) (2026-12-02)


### Features

* **spa:** make room for Tracon's navigation mark and use the shared row tones ([#27](https://github.com/cosmicspork/workboard/issues/27)) ([9d8128c](https://github.com/cosmicspork/workboard/commit/9d8128c502150b208ae84da465d1b82ef01212b6))


### Bug Fixes

* let tool schemas accept null for nullable fields ([#29](https://github.com/cosmicspork/workboard/issues/29)) ([5678a5d](https://github.com/cosmicspork/workboard/commit/5678a5d3492c57bdc1ea6f3961c22b66734fdf59))

## [0.7.0](https://github.com/cosmicspork/workboard/compare/v0.6.0...v0.7.0) (2026-12-01)


### Features

* follow linked Tracon work items live with events/subscribe ([#23](https://github.com/cosmicspork/workboard/issues/23)) ([9ff16da](https://github.com/cosmicspork/workboard/commit/9ff16daef6c7e200ae1bd83551df585452c56051))
* link tasks to Tracon work items and start one from a task ([#22](https://github.com/cosmicspork/workboard/issues/22)) ([b51d11c](https://github.com/cosmicspork/workboard/commit/b51d11c5c67e5688842208993061df862dcfe455))


### Bug Fixes

* ship the fonts' licence texts with the built page ([#18](https://github.com/cosmicspork/workboard/issues/18)) ([22cbaad](https://github.com/cosmicspork/workboard/commit/22cbaad83c5c9f5d1677d2c6af8f2dcfac5ecf3e))

## [0.6.0](https://github.com/cosmicspork/workboard/compare/v0.5.0...v0.6.0) (2026-11-29)


### Features

* Tracon navigation icon, new favicon and @tracon/ui 0.65 fonts ([#16](https://github.com/cosmicspork/workboard/issues/16)) ([faab258](https://github.com/cosmicspork/workboard/commit/faab258ba6e783f6ea245121e886cfb745348343))

## [0.5.0](https://github.com/cosmicspork/workboard/compare/v0.4.0...v0.5.0) (2026-11-24)


### Features

* **spa:** build the page on Tracon's shared UI kit ([#14](https://github.com/cosmicspork/workboard/issues/14)) ([8782cf7](https://github.com/cosmicspork/workboard/commit/8782cf70b44895dbf4116feb1cd1a28d56c555f6))

## [0.4.0](https://github.com/cosmicspork/workboard/compare/v0.3.0...v0.4.0) (2026-11-22)


### ⚠ BREAKING CHANGES

* refresh Jira through jira-review directly ([#9](https://github.com/cosmicspork/workboard/issues/9))

### Features

* refresh Jira through jira-review directly ([#9](https://github.com/cosmicspork/workboard/issues/9)) ([3eb3c12](https://github.com/cosmicspork/workboard/commit/3eb3c12927c7c56ddb6008db22eda4d5d48b8ce0))

## [0.3.0](https://github.com/cosmicspork/workboard/compare/v0.2.0...v0.3.0) (2026-11-21)


### Features

* expose the board's operations as plugin tools, one per HTTP route ([#7](https://github.com/cosmicspork/workboard/issues/7)) ([fa8cace](https://github.com/cosmicspork/workboard/commit/fa8cace7bc583f0788e3d11e98b5ce82645d97d9))

## [0.2.0](https://github.com/cosmicspork/workboard/compare/v0.1.0...v0.2.0) (2026-11-20)


### Features

* add dark mode with a light, dark, and auto theme toggle ([a9aaf85](https://github.com/cosmicspork/workboard/commit/a9aaf85b22c9c5197b6093ad353b08ec5d54ef01))
* add local morning workboard ([1dce100](https://github.com/cosmicspork/workboard/commit/1dce10036e4ad002025fdeb9d40f70785e9d6da3))
* add shared Workboard favicon assets ([d3b69e5](https://github.com/cosmicspork/workboard/commit/d3b69e5cb78adba772740335f0621a0a99f8e727))
* dark mode with a light, dark, and auto theme toggle ([7cdb364](https://github.com/cosmicspork/workboard/commit/7cdb36427f153b7a8f60967dd19dd3b20ef4a678))
* group the board by priority and filter by tags ([53a5c73](https://github.com/cosmicspork/workboard/commit/53a5c732c1fd05216d437ea1972102c76c678a21))
* read Jira through Tracon and add projects and tags ([e8d9e8e](https://github.com/cosmicspork/workboard/commit/e8d9e8e56ec33db6c8fff3963a4db910a3d77e78))
* run as a Tracon plugin with a UI, released with release-please ([#3](https://github.com/cosmicspork/workboard/issues/3)) ([20071fa](https://github.com/cosmicspork/workboard/commit/20071fac79b3ca96a3345255e56b0780c6c6e86d))
* show and copy the Workboard ID in the task editor ([a380de5](https://github.com/cosmicspork/workboard/commit/a380de5a04acb59245aaced9846703ce89ec2e84))
* show and copy the Workboard ID in the task editor ([93a5994](https://github.com/cosmicspork/workboard/commit/93a599495f6daec15344e24621d9963ad9a91338))


### Bug Fixes

* allow localhost workboard access ([62eea68](https://github.com/cosmicspork/workboard/commit/62eea6854817ecb192fdf308614dd4282182d064))

## 0.1.0

- Standalone local Rust/Svelte morning board with durable private SQLite tasks and reversible personal states.
- Manual read-only Jira refresh with account binding, source-status badges, and retained snapshots on failure.
- Today focus, review dates, Inbox bulk triage, standalone tasks, and local same-origin API protections.
