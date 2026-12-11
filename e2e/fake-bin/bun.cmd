@echo off
rem The fake bun of the UI tests (see fake-bun.ts).
node --no-warnings "%~dp0fake-bun.ts" %*
