# monorepo fixture

A small workspace for the package model (`crates/project`, `crates/core`):
the root and two packages, `@mono/core` and `@mono/app`, where the app depends
on the core with `workspace:*`. `scratch/` has a `package.json` that the
`workspaces` globs do not match.

Only `package.json` files and a minimal `bun.lock` are committed (Bun is this
repository's package manager). The tests copy the folder into a temporary
directory and add what a rule needs there: the lock files of the other
package managers (empty), `pnpm-workspace.yaml`, and `node_modules` with
installed versions. Nothing here is ever installed.
