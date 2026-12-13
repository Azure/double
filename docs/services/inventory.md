# Azure service inventory

The inventory establishes the complete list of known Azure services used as the coverage denominator. The target is full Azure parity at a known date, with an Azure Double release that matches that dated baseline. The [coverage catalog](README.md) shows this checkout's progress, and [azure-inventory.json](azure-inventory.json) contains the baseline's service identities, names, source links, source checksum, and date.

## Establish the list

The [inventory importer](../../factory/inventory/refresh.mjs) reconciles every product card in [Microsoft's Azure products directory](https://azure.microsoft.com/en-us/products/) with the [Azure documentation product directory](https://learn.microsoft.com/en-us/azure/). It does not filter to services already implemented or selected for a factory run. A product listed in several categories counts once by its canonical Product URL; different display names for that URL become aliases. Matching normalized names reconcile the two directories; the reviewed [documentation mappings](../../factory/inventory/documentation-mappings.json) resolve renamed entries and document why a category or capability is not a separate service. Unmatched documentation products are added automatically, not deferred until someone builds an emulator.

The directories are published product taxonomies, not enumerations of Resource Manager providers, resource types, pricing meters, or API operations. Their product entries define the primary counting unit. This deliberately retains the directories' generally available, preview, local-runtime, and legacy products; a listing is not a claim that Microsoft still sells or supports that product. The [supplemental list](../../factory/inventory/supplemental.json) records separately documented services absent from both directories, with a Microsoft source and a reason for each addition. These include Microsoft Graph, managed identities, and Azure Resource Graph. Graph and managed identities are distinct documented interfaces, not the directory's Graph Data Connect product or a second copy of Microsoft Entra ID. Review additional Microsoft service documentation and REST specifications during each inventory review, not only when registering a service; add any newly identified service missing from both directories to the supplemental list rather than silently excluding it from the denominator.

This is the complete known inventory from those recorded sources at its snapshot date, not a claim that either Microsoft directory proves every Azure interface has been discovered. The scope remains all Azure, not just those sources: any newly discovered service belongs in the inventory. The sources and counting rule remain visible so an omission can be corrected. A new service increases the denominator even before any emulator exists. Neither a provider registration nor an acceptance record changes that denominator.

The importer fetches the directories only when explicitly run. It parses the downloaded HTML in a headless browser with scripts and external requests disabled. It records facts and links, not copies of Microsoft's pages. Empty or incomplete cards, a source error, or fewer than 100 distinct entries in either directory fail the refresh instead of replacing the inventory with an empty or obviously truncated list. Every documentation entry is accounted for by a service link or an exclusion with a reason; the catalog checker verifies that reconciliation count.

## Refresh and review

Use the browser driver already pinned by [portal/package.json](../../portal/package.json); the refresh adds no dependency. Prepare that tooling once with `npm ci --prefix portal`. Set `PORTAL_BROWSER` to a locally installed Chromium-compatible browser, as in the [Portal browser checks](../portal.md), or install the pinned driver's browser with `node portal/node_modules/playwright-core/cli.js install chromium`.

Run these commands from the repository root:

```shell
node --test factory/inventory/refresh.test.mjs
node factory/inventory/refresh.mjs
cargo run --locked -p factory-prompts-check --bin prompts -- --service-catalog docs/services
cargo run --locked -p factory-prompts-check --bin prompts -- --check-service-catalog docs/services
```

The refresh prints the total known-service count, snapshot date, both directory counts, and supplemental count. Review the inventory diff for additions, removals, renamed products, URL changes, and duplicate aliases. If a new documentation entry is a renamed existing product, add a sourced mapping and refresh again rather than counting it twice. A registered provider's `inventory` field must match exactly one inventory ID. The catalog check rejects missing mappings, duplicate identities, inconsistent counts, invalid snapshots, and stale summaries. Adding support requires the separate [service-delivery acceptance gate](../design/workflows/service-build.md#service-catalog).

For reproducible offline import, download both source pages separately and pass `--html <products-file> --docs-html <documentation-file> --as-of YYYY-MM-DD` to the importer. The resulting source checksums identify the exact inputs. The date is the observation date, not a claim about a service's release date.

## Weekly updates and releases

The [inventory refresh workflow](../../.github/workflows/azure-inventory.yml) runs every Monday at 09:00 UTC on the default branch and can also be started manually. It tests the importer, fetches and reconciles both current directories, regenerates the dated inventory and public summaries, validates the catalog, and proposes one pull request per snapshot date. It never merges a change or upgrades a service's support claim automatically. Repository Actions settings must permit GitHub Actions to create pull requests; otherwise the proposal step fails visibly.

The update job runs its checks before pushing because pull requests created with `GITHUB_TOKEN` do not start ordinary pull-request workflows. Maintainers can run additional checks before merging. Changes to the supplemental list and counting rules require review alongside the source evidence, rather than an agent inventing a total.

A release's Git tag pins its dated inventory and coverage records with its code. Later weekly inventory updates change the development baseline, not earlier release claims. Service breadth and full parity are different: one passed scenario gives a service partial coverage, not complete API or behavior parity. Reaching every service on the bar does not by itself establish the full-parity release goal.
