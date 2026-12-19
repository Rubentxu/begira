// BEG-158 — Pure tests for native host version/contract compatibility,
// popup mismatch warnings, reproducible extension ZIP packaging, and
// multi-browser Native Messaging registration.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmodSync, existsSync, lstatSync, mkdtempSync, mkdirSync, readFileSync, rmSync, symlinkSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const EXT = fileURLToPath(new URL("../", import.meta.url));
const TAB = { id: 7, url: "https://app.example/work" };
const PROBE = {
  documentId: "doc-1",
  origin: "https://app.example",
  pathname: "/work",
  queryKeys: [],
  capabilities: ["route", "focus", "control"],
  subFrameCount: 0,
  hasHistory: true,
};

function loadModule(file) {
  const code = readFileSync(file, "utf8");
  const ctx = vm.createContext({
    console, setTimeout, clearTimeout, setInterval, clearInterval,
    URLSearchParams, URL,
  });
  vm.runInContext(code, ctx, { filename: file });
  return vm.runInContext("globalThis", ctx);
}

function makeMockChrome(statusReply, extensionVersion = "0.1.0") {
  const sent = [];
  const stops = [];
  const msgListeners = [];
  const port = {
    postMessage: (msg) => {
      sent.push(msg);
      if (msg.type === "status" && statusReply !== null) {
        const reply = typeof statusReply === "function" ? statusReply(msg) : statusReply;
        for (const fn of msgListeners) fn(reply);
      }
    },
    onMessage: { addListener: (fn) => msgListeners.push(fn) },
    onDisconnect: { addListener: () => {} },
    disconnect: () => {},
  };
  return {
    sent,
    stops,
    api: {
      runtime: {
        getManifest: () => ({ manifest_version: 3, version: extensionVersion }),
        onMessage: { addListener: () => {} },
        connectNative: () => port,
      },
      tabs: {
        query: async () => [TAB],
        sendMessage: async (tabId, msg) => {
          if (msg.type === "begira-probe") return PROBE;
          if (msg.type === "begira-stop") { stops.push(tabId); return {}; }
          return {};
        },
        onUpdated: { addListener: () => {} },
        onRemoved: { addListener: () => {} },
      },
      scripting: { executeScript: async () => [{}] },
    },
  };
}

function sender() {
  return { tab: { id: TAB.id }, frameId: 0, url: "https://app.example/work" };
}

test("packaging: background blocks data on missing/mismatched contract while preserving revoke", async () => {
  const factory = loadModule(`${EXT}background.js`).__begiraBackgroundFactory;
  assert.equal(factory.EXPECTED_CONTRACT_VERSION, 1);

  // Direct helper checks.
  const missing = factory.evaluateHostCompatibility({ type: "status", sharing: false }, 1, "0.1.0");
  assert.equal(missing.compatible, false);
  assert.equal(missing.status, "contract-missing");
  assert.match(missing.warning, /contractVersion/);

  const older = factory.evaluateHostCompatibility(
    { type: "status", hostVersion: "0.0.9", contractVersion: 0 }, 1, "0.1.0",
  );
  assert.equal(older.compatible, false);
  assert.equal(older.status, "contract-mismatch");
  assert.match(older.warning, /v0/);

  const newer = factory.evaluateHostCompatibility(
    { type: "status", hostVersion: "1.0.0", contractVersion: 2 }, 1, "0.1.0",
  );
  assert.equal(newer.compatible, false);
  assert.equal(newer.status, "contract-mismatch");
  assert.match(newer.warning, /v2/);

  const rejected = factory.evaluateHostCompatibility(
    { type: "rejected", reason: "unknown-type" }, 1, "0.1.0",
  );
  assert.equal(rejected.compatible, false);
  assert.equal(rejected.status, "contract-missing");

  // Full background lifecycle: missing contractVersion.
  const mockMissing = makeMockChrome({ type: "status", sharing: false });
  const bgMissing = factory.createBackground(mockMissing.api);
  const resMissing = await bgMissing.shareActiveTab();
  assert.equal(resMissing.ok, true);
  assert.equal(mockMissing.sent[0].type, "status");
  assert.equal(mockMissing.sent.some((m) => m.type === "grant"), false, "must not send grant");
  assert.equal(bgMissing.getState().hostCompatibility.compatible, false);
  assert.equal(bgMissing.getState().hostCompatibility.status, "contract-missing");
  assert.match(bgMissing.getState().hostCompatibility.warning, /install-host\.sh/);

  const changeResult = bgMissing.handleContentMessage(
    { type: "begira-change", documentId: "doc-1", event: { kind: "route", pathname: "/secret", queryKeys: [] } },
    sender(),
  );
  assert.equal(changeResult, "host-contract-missing");
  assert.equal(mockMissing.sent.some((m) => m.type === "change"), false, "must not leak page data");

  const stopMissing = bgMissing.stopSharing();
  assert.equal(stopMissing.ok, true);
  assert.equal(bgMissing.getState().sharing, false);
  assert.deepEqual(mockMissing.stops, [TAB.id]);
  assert.equal(mockMissing.sent.some((m) => m.type === "revoke"), true, "revoke must still work");

  // Full background lifecycle: incompatible contractVersion.
  const mockMismatch = makeMockChrome({ type: "status", hostVersion: "2.0.0", contractVersion: 99 });
  const bgMismatch = factory.createBackground(mockMismatch.api);
  await bgMismatch.shareActiveTab();
  assert.equal(mockMismatch.sent.some((m) => m.type === "grant"), false, "must not send grant");
  assert.equal(
    bgMismatch.handleContentMessage(
      { type: "begira-change", documentId: "doc-1", event: { kind: "focus", focused: true, visibility: "visible" } },
      sender(),
    ),
    "host-contract-mismatch",
  );
  assert.equal(mockMismatch.sent.some((m) => m.type === "change"), false, "must not leak page data");
  assert.equal(bgMismatch.stopSharing().ok, true);
  assert.equal(bgMismatch.getState().sharing, false);
});

test("packaging: background warns on material binary version skew while matching contract", async () => {
  const factory = loadModule(`${EXT}background.js`).__begiraBackgroundFactory;
  const mock = makeMockChrome({ type: "status", hostVersion: "0.2.0", contractVersion: 1 }, "0.1.0");
  const bg = factory.createBackground(mock.api);
  await bg.shareActiveTab();
  const state = bg.getState();
  assert.equal(state.hostVersion, "0.2.0");
  assert.equal(state.contractVersion, 1);
  assert.equal(state.hostCompatibility.compatible, true);
  assert.equal(state.hostCompatibility.status, "version-mismatch");
  assert.match(state.hostCompatibility.warning, /0\.2\.0.*0\.1\.0/);
  assert.equal(mock.sent.some((m) => m.type === "grant"), true, "matching contract allows grant");

  // Guard: late callbacks from a superseded port must not affect the current port.
  const ports = [];
  const raceApi = {
    runtime: {
      getManifest: () => ({ manifest_version: 3, version: "0.1.0" }),
      onMessage: { addListener: () => {} },
      connectNative: () => {
        const msgListeners = [];
        const discListeners = [];
        const p = {
          postMessage: () => {},
          onMessage: { addListener: (fn) => msgListeners.push(fn) },
          onDisconnect: { addListener: (fn) => discListeners.push(fn) },
          disconnect: () => {},
          _emitMessage: (m) => msgListeners.forEach((fn) => fn(m)),
          _emitDisconnect: () => discListeners.forEach((fn) => fn()),
        };
        ports.push(p);
        return p;
      },
    },
    tabs: {
      query: async () => [TAB],
      sendMessage: async (tabId, msg) => (msg.type === "begira-probe" ? PROBE : {}),
      onUpdated: { addListener: () => {} },
      onRemoved: { addListener: () => {} },
    },
    scripting: { executeScript: async () => [{}] },
  };
  const bgRace = factory.createBackground(raceApi);
  bgRace.connectPort();
  bgRace.connectPort();
  assert.equal(ports.length, 2);
  ports[1]._emitMessage({ type: "status", hostVersion: "0.1.0", contractVersion: 1 });
  assert.equal(bgRace.getState().hostCompatibility.compatible, true);
  // Stale port fires mismatch message and disconnect: must be ignored.
  ports[0]._emitMessage({ type: "status", hostVersion: "9.9.9", contractVersion: 99 });
  ports[0]._emitDisconnect();
  assert.equal(bgRace.getState().hostConnected, true);
  assert.equal(bgRace.getState().hostCompatibility.compatible, true);
  assert.equal(bgRace.getState().hostVersion, "0.1.0");
});

test("packaging: popup renders version mismatch warning clearly without hiding status", () => {
  const factory = loadModule(`${EXT}background.js`).__begiraBackgroundFactory;
  const popup = loadModule(`${EXT}popup.js`).__begiraPopup;

  // Initial state before clicking Share (status="unknown") must NOT warn.
  const initialBg = factory.createBackground(makeMockChrome(null).api);
  const initialText = popup.renderStateText(initialBg.getState());
  assert.doesNotMatch(initialText, /Version warning:/);

  // Connected with handshake still pending (status="unknown") must NOT warn.
  const pendingText = popup.renderStateText({
    sharing: true, origin: "https://app.example", documentId: "doc-1",
    pathname: "/work", capabilities: ["route"], subFrameCount: 0,
    hostConnected: true, expectedContractVersion: 1,
    hostVersion: null, contractVersion: null,
    hostCompatibility: { status: "unknown", compatible: null, warning: null },
  });
  assert.doesNotMatch(pendingText, /Version warning:/);

  const mismatchText = popup.renderStateText({
    sharing: true, origin: "https://app.example", documentId: "doc-1",
    pathname: "/work", capabilities: ["route"], subFrameCount: 0,
    hostConnected: true, expectedContractVersion: 1,
    hostVersion: "0.0.9", contractVersion: 0,
    hostCompatibility: {
      status: "contract-mismatch",
      compatible: false,
      warning: "Native host contract v0 does not match extension contract v1.",
    },
  });
  assert.match(mismatchText, /Compartiendo/);
  assert.match(mismatchText, /v0\.0\.9, contract v0/);
  assert.match(mismatchText, /Version warning:.*v0.*v1/);

  const missingText = popup.renderStateText({
    sharing: false, hostConnected: true,
    expectedContractVersion: 1, contractVersion: null,
  });
  assert.match(missingText, /Version warning:.*contractVersion/);

  const okText = popup.renderStateText({
    sharing: false, hostConnected: true,
    expectedContractVersion: 1, hostVersion: "0.1.0", contractVersion: 1,
    hostCompatibility: {
      status: "compatible", compatible: true,
      hostVersion: "0.1.0", contractVersion: 1, warning: null,
    },
  });
  assert.match(okText, /v0\.1\.0, contract v1/);
  assert.doesNotMatch(okText, /Version warning:/);

  const legacyText = popup.renderStateText({ sharing: false, hostConnected: false });
  assert.doesNotMatch(legacyText, /Version warning:/);
});

test("packaging: package-extension.sh produces reproducible zip with only runtime files", (t) => {
  const tmp = mkdtempSync(join(tmpdir(), "beg158-zip-"));
  t.after(() => rmSync(tmp, { recursive: true, force: true }));

  const out1 = join(tmp, "ext-a.zip");
  const out2 = join(tmp, "ext-b.zip");
  const script = join(EXT, "package-extension.sh");
  const env = { ...process.env, SOURCE_DATE_EPOCH: "1704067200" };

  execFileSync("bash", [script, "--out", out1], { env, encoding: "utf8" });
  execFileSync("bash", [script, "--out", out2], { env, encoding: "utf8" });

  const sha1 = createHash("sha256").update(readFileSync(out1)).digest("hex");
  const sha2 = createHash("sha256").update(readFileSync(out2)).digest("hex");
  assert.equal(sha1, sha2, "two builds must produce identical SHA-256");

  const inspectRaw = execFileSync("python3", ["-c", `
import json, sys, zipfile
with zipfile.ZipFile(sys.argv[1], "r") as zf:
    names = zf.namelist()
    manifest = json.loads(zf.read("manifest.json").decode("utf-8"))
    dates = sorted(set(i.date_time for i in zf.infolist()))
print(json.dumps({"names": names, "manifest": manifest, "dates": dates}))
`, out1], { encoding: "utf8" });
  const info = JSON.parse(inspectRaw);
  assert.deepEqual(
    info.names,
    ["background.js", "content.js", "manifest.json", "popup.html", "popup.js"],
  );
  assert.deepEqual(info.dates, [[2024, 1, 1, 0, 0, 0]]);
  assert.equal(info.manifest.host_permissions, undefined);
  assert.equal((info.manifest.permissions || []).includes("debugger"), false);
});

test("packaging: install-host.sh supports multi-browser, --dry-run, and --uninstall with temp HOME", (t) => {
  const tmp = mkdtempSync(join(tmpdir(), "beg158-install-"));
  t.after(() => rmSync(tmp, { recursive: true, force: true }));

  const fakeHome = join(tmp, "home");
  const fakeBin = join(tmp, "begira");
  mkdirSync(fakeHome, { recursive: true });
  writeFileSync(fakeBin, "#!/bin/sh\nexit 0\n");
  chmodSync(fakeBin, 0o755);

  const script = join(EXT, "install-host.sh");
  const env = { ...process.env, HOME: fakeHome };
  const extId = "abcdefghijklmnopqrstuvwxyzabcdef";

  const paths = {
    chrome: join(fakeHome, ".config/google-chrome/NativeMessagingHosts/com.begira.tab.json"),
    chromium: join(fakeHome, ".config/chromium/NativeMessagingHosts/com.begira.tab.json"),
    brave: join(fakeHome, ".config/BraveSoftware/Brave-Browser/NativeMessagingHosts/com.begira.tab.json"),
    edge: join(fakeHome, ".config/microsoft-edge/NativeMessagingHosts/com.begira.tab.json"),
  };

  // --dry-run --browser all touches nothing.
  const dryOut = execFileSync(
    "bash", [script, "--bin", fakeBin, "--extension-id", extId, "--browser", "all", "--dry-run"],
    { env, encoding: "utf8" },
  );
  assert.match(dryOut, /google-chrome/);
  assert.match(dryOut, /chromium/);
  assert.match(dryOut, /BraveSoftware\/Brave-Browser/);
  assert.match(dryOut, /microsoft-edge/);
  for (const p of Object.values(paths)) assert.equal(existsSync(p), false);

  // Default installs Chrome + any browser whose config dir exists (only Brave here).
  mkdirSync(join(fakeHome, ".config/BraveSoftware/Brave-Browser"), { recursive: true });
  execFileSync(
    "bash", [script, "--bin", fakeBin, "--extension-id", extId],
    { env, encoding: "utf8" },
  );
  assert.equal(existsSync(paths.chrome), true);
  assert.equal(existsSync(paths.brave), true);
  assert.equal(existsSync(paths.chromium), false);
  assert.equal(existsSync(paths.edge), false);

  const chromeManifest = JSON.parse(readFileSync(paths.chrome, "utf8"));
  assert.equal(chromeManifest.name, "com.begira.tab");
  assert.equal(chromeManifest.path, fakeBin);
  assert.equal(chromeManifest.type, "stdio");
  assert.deepEqual(chromeManifest.allowed_origins, [`chrome-extension://${extId}/`]);

  // --browser all installs all four.
  execFileSync(
    "bash", [script, "--bin", fakeBin, "--extension-id", extId, "--browser", "all"],
    { env, encoding: "utf8" },
  );
  for (const p of Object.values(paths)) assert.equal(existsSync(p), true);

  // --uninstall --dry-run removes nothing.
  execFileSync("bash", [script, "--uninstall", "--browser", "all", "--dry-run"], { env, encoding: "utf8" });
  for (const p of Object.values(paths)) assert.equal(existsSync(p), true);

  // --uninstall --browser brave removes only Brave.
  execFileSync("bash", [script, "--uninstall", "--browser", "brave"], { env, encoding: "utf8" });
  assert.equal(existsSync(paths.brave), false);
  assert.equal(existsSync(paths.chrome), true);
  assert.equal(existsSync(paths.chromium), true);
  assert.equal(existsSync(paths.edge), true);

  // Unknown browser exits non-zero.
  const bad = spawnSync("bash", [script, "--browser", "safari"], { env, encoding: "utf8" });
  assert.equal(bad.status, 2);

  // Explicit nonexistent --bin must fail instead of falling back.
  const badBin = spawnSync(
    "bash", [script, "--bin", join(tmp, "does-not-exist"), "--browser", "chrome"],
    { env, encoding: "utf8" },
  );
  assert.equal(badBin.status, 1);
  assert.match(badBin.stderr, /not executable/);

  // --uninstall removes dangling symlinks too.
  symlinkSync(join(tmp, "missing-target.json"), paths.brave);
  assert.equal(lstatSync(paths.brave).isSymbolicLink(), true);
  execFileSync("bash", [script, "--uninstall", "--browser", "brave"], { env, encoding: "utf8" });
  assert.throws(() => lstatSync(paths.brave));
});
