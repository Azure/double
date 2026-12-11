# Prepare a release

**Start:** A maintainer selects a candidate commit and requests a release. A passing service run or an open pull request does not trigger a release. The release runner starts from that commit with the previous release, supported data formats, and declared compatibility changes.

| Step | Check and next action |
|---|---|
| Choose the version | Compare public interfaces and saved-data compatibility separately. Use [Semantic Versioning](https://semver.org/); an incompatible change to either requires the appropriate major version. |
| Build and exercise the candidate | Build the distributable package and run [acceptance](../factory.md#acceptance-environment) against that package. A failed required scenario returns the candidate for repair. |
| Prove the upgrade paths | Invoke [saved-state upgrade](state-upgrade.md) on disposable copies from each supported source format, including required intermediate releases. Test restoration after interruption. List only tested downgrade paths. |
| Prepare the release record | Pair the exact artifact with its coverage and upgrade guidance. Return the candidate and results for review. Publishing a release requires release authority separate from permission to open a service pull request. |
