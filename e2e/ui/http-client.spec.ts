// The HTTP client UI: run icons in the gutter, the Response window and the
// environment picker, against a local server this test starts. All HTTP work
// happens in Rust; this checks that the view drives it and shows the answer.
import fs from "node:fs";
import http from "node:http";
import type { AddressInfo } from "node:net";
import path from "node:path";

import { editor, expect, openApp, openFile, test } from "./harness";

const RUN = "ControlOrMeta+Enter";

test.use({ fixture: "http" });

interface TestServer {
  port: number;
  close(): Promise<void>;
}

/** `/users` answers JSON, `/whoami` echoes `X-Env`, `/slow` never answers. */
async function startServer(): Promise<TestServer> {
  const open = new Set<import("node:net").Socket>();
  const server = http.createServer((request, response) => {
    if (request.url === "/users") {
      response.setHeader("Content-Type", "application/json");
      response.end('{"users":[{"id":1,"name":"Ada"},{"id":2,"name":"Grace"}]}');
    } else if (request.url === "/whoami") {
      response.setHeader("Content-Type", "application/json");
      response.end(JSON.stringify({ env: request.headers["x-env"] }));
    }
    // /slow: no answer until the client goes away.
  });
  server.on("connection", (socket) => {
    open.add(socket);
    socket.on("close", () => open.delete(socket));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return {
    port: (server.address() as AddressInfo).port,
    close: () =>
      new Promise<void>((resolve) => {
        for (const socket of open) socket.destroy();
        server.close(() => {
          resolve();
        });
      }),
  };
}

function writeEnvironments(project: string, port: number): void {
  const host = `http://127.0.0.1:${String(port)}`;
  fs.writeFileSync(
    path.join(project, "http-client.env.json"),
    JSON.stringify({ local: { host, name: "local" }, other: { host, name: "other" } }),
  );
}

test("run a request from the gutter, read the JSON, cancel a slow one and switch environment", async ({
  page,
  project,
}) => {
  const server = await startServer();
  try {
    writeEnvironments(project, server.port);
    await openApp(page, project);
    await openFile(page, "ui.http");

    // One run icon per request, from Rust's parser.
    const markers = page.getByTestId("http-run-marker");
    await expect(markers).toHaveCount(3);
    await expect(markers.nth(0)).toHaveAttribute("data-line", "2");

    // Without an environment `{{host}}` is undefined, so nothing is sent; the
    // window opens and offers the environments next to the file.
    await markers.nth(0).click();
    await expect(page.getByTestId("http-window")).toBeVisible();
    await page.getByTestId("http-env").selectOption("local");
    await markers.nth(0).click();
    await expect(page.getByTestId("http-status")).toHaveText("200 OK");
    await expect(page.getByTestId("http-meta")).toContainText("ms");
    // The body is pretty-printed by Rust: one row per line.
    await expect(page.getByTestId("http-body")).toContainText('"name": "Ada"');
    await expect(page.getByTestId("http-body").locator(".http-row").nth(1)).toContainText("users");

    // Headers tab.
    await page.getByTestId("http-tab-headers").click();
    await expect(page.getByTestId("http-headers")).toContainText("content-type");
    await page.getByTestId("http-tab-body").click();

    // A slow request: Cancel ends it.
    await markers.nth(1).click();
    await expect(page.getByTestId("http-status")).toHaveText("Running…");
    await expect(page.getByTestId("http-cancel")).toBeEnabled();
    await page.getByTestId("http-cancel").click();
    await expect(page.getByTestId("http-status")).toHaveText("Cancelled");
    await expect(page.getByTestId("http-cancel")).toBeDisabled();

    // Keyboard: Ctrl+Enter sends the request at the caret; Escape cancels.
    await editor(page).locator(".cm-line").nth(5).click();
    await page.keyboard.press(RUN);
    await expect(page.getByTestId("http-status")).toHaveText("Running…");
    await page.getByTestId("http-cancel").press("Escape");
    await expect(page.getByTestId("http-status")).toHaveText("Cancelled");

    // Switching the environment changes what the next request sends.
    await editor(page).locator(".cm-line").nth(8).click();
    await page.getByTestId("http-env").selectOption("other");
    await page.keyboard.press(RUN);
    await expect(page.getByTestId("http-body")).toContainText('"env": "other"');
    await page.getByTestId("http-env").selectOption("local");
    await editor(page).locator(".cm-line").nth(8).click();
    await page.keyboard.press(RUN);
    await expect(page.getByTestId("http-body")).toContainText('"env": "local"');

    // The history of the file lists the earlier responses.
    const history = page.getByTestId("http-history");
    await expect(history.locator("option")).toHaveCount(5);

    // Save the body to a file in the project.
    await page.getByTestId("http-save").click();
    await page.getByTestId("http-save-path").fill("out.json");
    await page.getByTestId("http-save-ok").click();
    await expect(page.getByTestId("http-save-form")).toBeHidden();
    expect(fs.readFileSync(path.join(project, "out.json"), "utf8")).toContain("local");
  } finally {
    await server.close();
  }
});

test("opening the window from the bottom bar loads the environments and the file's last response", async ({
  page,
  project,
}) => {
  const server = await startServer();
  try {
    writeEnvironments(project, server.port);
    fs.writeFileSync(path.join(project, "other.http"), "GET {{host}}/whoami\nX-Env: {{name}}\n");
    await openApp(page, project);
    await openFile(page, "ui.http");
    const stripe = page.getByTestId("stripe-http");
    const environment = page.getByTestId("http-env");
    const body = page.getByTestId("http-body");
    const markers = page.locator(".editor-host:not([hidden])").getByTestId("http-run-marker");

    // Nothing was sent yet, and the picker already lists the environments.
    await stripe.click();
    await expect(environment.locator("option")).toHaveText(["No environment", "local", "other"]);
    // The first send uses the picker's choice.
    await environment.selectOption("local");
    await markers.nth(2).click();
    await expect(body).toContainText('"env": "local"');

    // Another file's response takes over the window.
    await openFile(page, "other.http");
    await expect(markers).toHaveCount(1);
    await environment.selectOption("other");
    await markers.click();
    await expect(body).toContainText('"env": "other"');
    await stripe.click();
    await expect(page.getByTestId("http-window")).toBeHidden();

    // Back on the first file, the window opens on that file's last response.
    await openFile(page, "ui.http");
    await stripe.click();
    await expect(body).toContainText('"env": "local"');
  } finally {
    await server.close();
  }
});

test("the environment picker follows the active .http file", async ({ page, project }) => {
  // Nothing is sent here, so no server is needed.
  writeEnvironments(project, 9);
  fs.mkdirSync(path.join(project, "api"));
  fs.writeFileSync(
    path.join(project, "api", "http-client.env.json"),
    JSON.stringify({ staging: { host: "http://127.0.0.1:9" } }),
  );
  fs.writeFileSync(path.join(project, "api", "deep.http"), "GET {{host}}/users\n");
  await openApp(page, project);
  const environment = page.getByTestId("http-env");
  const options = environment.locator("option");

  // Opened over a file that is not an .http file: nothing to list yet.
  await openFile(page, "payload.txt");
  await page.getByTestId("stripe-http").click();
  await expect(environment).toBeDisabled();

  await openFile(page, "ui.http");
  await expect(options).toHaveText(["No environment", "local", "other"]);
  await environment.selectOption("local");

  // The choice stays while another kind of file is active.
  await openFile(page, "payload.txt");
  await openFile(page, "ui.http");
  await expect(environment).toHaveValue("local");

  // A file in another folder has its own list, without that choice.
  await openFile(page, "api/deep.http");
  await expect(options).toHaveText(["No environment", "staging"]);
  await expect(environment).toHaveValue("");

  await openFile(page, "ui.http");
  await expect(options).toHaveText(["No environment", "local", "other"]);
});

test("a request that cannot be sent says why and the window stays usable", async ({
  page,
  project,
}) => {
  const server = await startServer();
  try {
    writeEnvironments(project, server.port);
    await openApp(page, project);
    await openFile(page, "ui.http");
    // `{{name}}` is undefined without an environment: Rust refuses, nothing is sent.
    await page.getByTestId("http-run-marker").nth(2).click();
    await expect(page.getByTestId("http-status")).toHaveText(/Undefined|unresolved|name/i);
    await expect(page.getByTestId("http-cancel")).toBeDisabled();
  } finally {
    await server.close();
  }
});
