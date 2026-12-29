# Changelog

## [0.2.1](https://github.com/noahdgrant/nestegg/compare/v0.2.0...v0.2.1) (2026-12-29)


### Bug Fixes

* **core:** old changes are laid over a book that a sync tool replaced ([#76](https://github.com/noahdgrant/nestegg/issues/76)) ([ab3e409](https://github.com/noahdgrant/nestegg/commit/ab3e409e097cc023ca39cdc137b489615e0ea0a3)), closes [#72](https://github.com/noahdgrant/nestegg/issues/72)
* **core:** refuse a change to a book whose file was moved ([#71](https://github.com/noahdgrant/nestegg/issues/71)) ([e9f6a9e](https://github.com/noahdgrant/nestegg/commit/e9f6a9e9e20079d85481ee4c92d4b0003a448747)), closes [#65](https://github.com/noahdgrant/nestegg/issues/65)
* **desktop,server:** keep to the book NESTEGG_BOOK or --book names ([#62](https://github.com/noahdgrant/nestegg/issues/62)) ([bb43d11](https://github.com/noahdgrant/nestegg/commit/bb43d11910e964544b67576ed995226c7ce17422)), closes [#61](https://github.com/noahdgrant/nestegg/issues/61) [#63](https://github.com/noahdgrant/nestegg/issues/63)
* **server:** keep a named book out of the usual config folder's guide ([#70](https://github.com/noahdgrant/nestegg/issues/70)) ([78511b4](https://github.com/noahdgrant/nestegg/commit/78511b4ea1f56c73743e368f62936b667ecf0adc)), closes [#64](https://github.com/noahdgrant/nestegg/issues/64)


### Performance Improvements

* **plugins:** save an import as one unit ([#79](https://github.com/noahdgrant/nestegg/issues/79)) ([5bf3e00](https://github.com/noahdgrant/nestegg/commit/5bf3e0042fad074c9601fb72582307c86ccbf67e)), closes [#77](https://github.com/noahdgrant/nestegg/issues/77) [#78](https://github.com/noahdgrant/nestegg/issues/78)

## [0.2.0](https://github.com/noahdgrant/nestegg/compare/v0.1.0...v0.2.0) (2026-12-09)


### Features

* add the golden egg logo ([#34](https://github.com/noahdgrant/nestegg/issues/34)) ([4c1148a](https://github.com/noahdgrant/nestegg/commit/4c1148a1d1de5726688bac6183b5b0b2dcb5cfa7))
* back up the book automatically, with backup and restore commands ([#14](https://github.com/noahdgrant/nestegg/issues/14)) ([6b9e1eb](https://github.com/noahdgrant/nestegg/commit/6b9e1ebba170f0d53eddbbab43e074d046f7a97e)), closes [#1](https://github.com/noahdgrant/nestegg/issues/1)
* **budget:** choose which accounts a budget covers ([#25](https://github.com/noahdgrant/nestegg/issues/25)) ([c573553](https://github.com/noahdgrant/nestegg/commit/c57355322d6cb51f4c588c9395b898cd34215d8e))
* **budget:** count transfers across the budget's edge as a category ([#28](https://github.com/noahdgrant/nestegg/issues/28)) ([7638213](https://github.com/noahdgrant/nestegg/commit/7638213a59ded5ed2fef529bac2e799895ac454f))
* **budget:** custom budget plans and fixed amounts in plans ([#24](https://github.com/noahdgrant/nestegg/issues/24)) ([15ce073](https://github.com/noahdgrant/nestegg/commit/15ce073c965bbe2fcc716b2897b86fbb149b9911))
* **budget:** start from a budget plan ([#21](https://github.com/noahdgrant/nestegg/issues/21)) ([94bb50e](https://github.com/noahdgrant/nestegg/commit/94bb50e5744d05203cf3729bec7ce4c60d08bf81))
* **budget:** targets for groups of categories, ranges, and saving ([#20](https://github.com/noahdgrant/nestegg/issues/20)) ([ec4d9ff](https://github.com/noahdgrant/nestegg/commit/ec4d9ff584d6154a31055ed19453155428326f60))
* **currency:** count each currency in its own smallest unit ([#40](https://github.com/noahdgrant/nestegg/issues/40)) ([818b69a](https://github.com/noahdgrant/nestegg/commit/818b69ae0bf46f8174afbd1d16b8313a554fe8da))
* **desktop:** add a Tauri desktop app with installers for Linux, macOS and Windows ([#48](https://github.com/noahdgrant/nestegg/issues/48)) ([a582059](https://github.com/noahdgrant/nestegg/commit/a582059433725ad9647b1d4972303cebe29b8ef1))
* export the book to CSV and a ledger journal ([#15](https://github.com/noahdgrant/nestegg/issues/15)) ([f711c8a](https://github.com/noahdgrant/nestegg/commit/f711c8aaa889264df122d3d043fd062951c58fca)), closes [#2](https://github.com/noahdgrant/nestegg/issues/2)
* **goals:** a Goals page for things you're saving toward ([#36](https://github.com/noahdgrant/nestegg/issues/36)) ([6a6efd6](https://github.com/noahdgrant/nestegg/commit/6a6efd60284e970b1772a3d5580b9fbb47fc9b12))
* **investments:** an Investments page for TFSAs, RRSPs and other investments ([#33](https://github.com/noahdgrant/nestegg/issues/33)) ([8dd2469](https://github.com/noahdgrant/nestegg/commit/8dd2469cc72adc2acedb7bd1f65bb78558ae6e7a))
* let people choose the folder their book is kept in ([#49](https://github.com/noahdgrant/nestegg/issues/49)) ([a8c76d2](https://github.com/noahdgrant/nestegg/commit/a8c76d29d9202c9e8c6a2237af16b189e109893c))
* MCP server and Claude plugin ([#51](https://github.com/noahdgrant/nestegg/issues/51)) ([fb65fdf](https://github.com/noahdgrant/nestegg/commit/fb65fdf0113fc8cd63f874759f7b987a27354315))
* **plugins:** add a Journal page with a postings editor ([#44](https://github.com/noahdgrant/nestegg/issues/44)) ([8f39b7c](https://github.com/noahdgrant/nestegg/commit/8f39b7cc0e7a85b2953b1bf6c9812779db02cb2e)), closes [#12](https://github.com/noahdgrant/nestegg/issues/12)
* **plugins:** add an Exchange rates page ([#42](https://github.com/noahdgrant/nestegg/issues/42)) ([bf8e9dd](https://github.com/noahdgrant/nestegg/commit/bf8e9dd9bb87eaa895563f004bd159a1c49b9e50)), closes [#4](https://github.com/noahdgrant/nestegg/issues/4)
* **plugins:** upgrade a plugin's stored data with plugin.migrate ([#38](https://github.com/noahdgrant/nestegg/issues/38)) ([addc50e](https://github.com/noahdgrant/nestegg/commit/addc50e1028cfdc539af3926dec6b7e30478f975)), closes [#3](https://github.com/noahdgrant/nestegg/issues/3)
* **release:** ship binaries for every OS and publish to crates.io ([#41](https://github.com/noahdgrant/nestegg/issues/41)) ([31b1cce](https://github.com/noahdgrant/nestegg/commit/31b1cce1b5a149d2272f82cf58cd02995067a1d7)), closes [#6](https://github.com/noahdgrant/nestegg/issues/6)
* **server:** welcome new books with accounts, GnuCash and a first import ([#45](https://github.com/noahdgrant/nestegg/issues/45)) ([c29661e](https://github.com/noahdgrant/nestegg/commit/c29661eeb036b8d1c9dd9f9edcb3d755ab0b5655)), closes [#7](https://github.com/noahdgrant/nestegg/issues/7)
* show the whole month against income on the Budget and Spending pages ([#47](https://github.com/noahdgrant/nestegg/issues/47)) ([12c1102](https://github.com/noahdgrant/nestegg/commit/12c110238d47e3ad387b3383f4674cb11013823b))
* **spending-chart:** show spending by top-level group ([#29](https://github.com/noahdgrant/nestegg/issues/29)) ([ab5d3ca](https://github.com/noahdgrant/nestegg/commit/ab5d3cae3d5d637882002a8baf681d89cb2ef895))


### Bug Fixes

* **accounts-sidebar:** make adding an account easy to find ([#50](https://github.com/noahdgrant/nestegg/issues/50)) ([e5a42d4](https://github.com/noahdgrant/nestegg/commit/e5a42d4f79b3cf09c4c71b2163d79e7ca3144371))
* **budget:** don't count value changes or opening balances as saving ([#32](https://github.com/noahdgrant/nestegg/issues/32)) ([515ddbf](https://github.com/noahdgrant/nestegg/commit/515ddbfcfe535dd27d261484be9bbd669c14e395))
* **budget:** keep queries well under SQLite's view expansion limit ([#35](https://github.com/noahdgrant/nestegg/issues/35)) ([7e02c6f](https://github.com/noahdgrant/nestegg/commit/7e02c6f36aa91c0762b44b22f19d3732f508341c))
* **budget:** split income by percent without a stray cent, and line up columns ([#46](https://github.com/noahdgrant/nestegg/issues/46)) ([85794a7](https://github.com/noahdgrant/nestegg/commit/85794a75c10d69b616f29a267e81e73cd0cafcf8))
* don't let an older Nestegg replace newer default plugins ([#31](https://github.com/noahdgrant/nestegg/issues/31)) ([5569483](https://github.com/noahdgrant/nestegg/commit/5569483c224a4b2795b44a4a1872ce6d75e3923b)), closes [#30](https://github.com/noahdgrant/nestegg/issues/30)
* **import-review:** keep picked categories when another row is approved ([#27](https://github.com/noahdgrant/nestegg/issues/27)) ([8e588cf](https://github.com/noahdgrant/nestegg/commit/8e588cf3867ef042fa632eaae78a74d66c1ed2f1)), closes [#26](https://github.com/noahdgrant/nestegg/issues/26)
* merge a transfer imported from both accounts into one ([#23](https://github.com/noahdgrant/nestegg/issues/23)) ([54bdf55](https://github.com/noahdgrant/nestegg/commit/54bdf55ec6257c27ded3c40cec346cdc9e0c2095)), closes [#22](https://github.com/noahdgrant/nestegg/issues/22)
