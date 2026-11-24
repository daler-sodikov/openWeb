# Test fixtures

Sample projects used by integration and end-to-end tests. Tests copy a
fixture into a temporary directory before editing it, so the files here are
never modified by a test run.

- `react-ts/`: React + TypeScript (M1, Playwright `ui` tests)
- planned: `next/` (M3), `vue/` (phase 4), `monorepo/` (M2/M3)

Fixtures are small, original sample code. Do not copy third-party projects in.
These files are test data: they are excluded from ESLint and Prettier.

## test-runners: Vitest variants

`test-runners/variants/vitest-3`, `vitest-4` and `vitest-5` hold only a
`package.json` (one devDependency, `vitest` at that major) and a `bun.lock`:
no sources and no `node_modules` are committed. They are for the tests that
run one test or rerun failed tests against the real Vitest of each major
(`crates/run-debug/tests/vitest_versions.rs`), because the name separator of
`-t` differs: a space on Vitest 3 and 4, `" > "` on Vitest 5. The tests copy
`test-runners/src` and `vitest.config.ts` into a scratch folder inside the
variant, so Node finds that variant's `node_modules`. Install them with:

```
bun install --cwd fixtures/test-runners/variants/vitest-3
bun install --cwd fixtures/test-runners/variants/vitest-4
bun install --cwd fixtures/test-runners/variants/vitest-5
```

Without that, the tests print "skipped: Vitest N is not installed" and pass.
To add a version, copy a variant folder, change the major in `package.json`
and run `bun install` in it (`bun add -d vitest@3` does the same).
