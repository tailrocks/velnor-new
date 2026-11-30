Approved the generator-only selector in the root release config. It reads the existing task's two exact versions as data and verifies the existing checked lock rows for both Ubuntu release runners. The generated musl jobs install and activate only the selected release tools after the ordinary locked setup. No named mise task runs.

The two root mise files match the base. The protected CI workflow, helper pin, authority inventory, and existing lint inputs stay in place. The changed release path must repeat the cold and replay proofs. Ordinary hosted Rust preparation and Generated workflows must succeed with zero installs of either release tool.

The [replanned Zigbuild task](https://github.com/tailrocks/velnor-new/issues/3166) records the change.
