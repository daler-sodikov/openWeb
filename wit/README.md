# Plugin interfaces

The WIT package `ferrule:plugin@0.1.0`: the plugin API that
`crates/plugin-host` will host (wasmtime component model). A plugin is a
component targeting the world `plugin-world`.

| File                | Interface       | Role                                               |
| ------------------- | --------------- | -------------------------------------------------- |
| `world.wit`         | `plugin-world`  | The world: what a plugin imports and exports       |
| `guest.wit`         | `guest`         | Exported by plugins: lifecycle, commands, settings |
| `types.wit`         | `types`         | Shared types: document ids, UTF-16 offsets, edits  |
| `editor.wit`        | `editor`        | Read open documents; edits as one undo step        |
| `notifications.wit` | `notifications` | Notices to the user                                |
| `settings.wit`      | `settings`      | Values of the settings the manifest declares       |
| `log.wit`           | `log`           | The plugin's log                                   |
| `permissions.wit`   | `permissions`   | Which permissions the user granted                 |
| `filesystem.wit`    | `filesystem`    | Project files (needs `readFiles` / `writeFiles`)   |
| `network.wit`       | `network`       | HTTPS to listed hosts (needs `network`)            |

Status: design only (PLG-1). The manifest, lifecycle, permission model and
versioning rule are in [docs/PLUGINS.md](../docs/PLUGINS.md); the reasons
are in [docs/ARCHITECTURE.md, ADR-001](../docs/ARCHITECTURE.md#adr-001-plugin-api-plg-1).
Any change to these files follows the versioning rule there.
