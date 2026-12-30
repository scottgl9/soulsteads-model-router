import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const [origin, phase] = process.argv.slice(2);
const fixture = JSON.parse(readFileSync(0, "utf8"));
const modulePath = process.env.SOULSTEADS_PLAYWRIGHT_MODULE;
const { chromium } = await import(modulePath ? pathToFileURL(modulePath).href : "playwright");
const browser = await chromium.launch({ executablePath: process.env.SOULSTEADS_CHROMIUM, chromiumSandbox: process.env.SOULSTEADS_CHROMIUM_SANDBOX === "1" });
const path = `${origin}/dashboard/setup/endpoints`;
const discovery = `${path}/discover`;
const endpoint = fixture.endpoint;

try {
  const page = await browser.newPage({ viewport: { width: 390, height: 740 } });
  page.setDefaultTimeout(7000);
  const errors = [];
  page.on("pageerror", error => errors.push(String(error)));
  await page.goto(`${origin}/dashboard`);
  if (phase === "save") await page.getByLabel("One-time enrollment code").fill(fixture.code);
  await page.locator("#operator-fields:enabled").waitFor();
  if (await page.getByLabel("Sign-in method").isVisible()) {
    await page.getByLabel("Sign-in method").selectOption("password");
  } else {
    assert.equal(await page.locator("#operator-method").inputValue(), "password",
      "a password-only account is already on the password form");
  }
  await page.getByLabel("Username").fill(fixture.username);
  await page.getByLabel("Password", { exact: true }).fill(fixture.password);
  const endpointReady = page.waitForResponse(response => response.url() === path && response.request().method() === "GET" && response.ok());
  await page.getByRole("button", { name: phase === "save" ? "Create account" : "Sign in", exact: true }).click();
  // Inspect the authenticated dashboard response. Playwright's API client
  // can send different loopback cookie and request headers than Chromium.
  const firstStatus = await (await endpointReady).json();
  assert.equal(firstStatus.can_save, true, "the owner can manage endpoints");

  const nav = page.getByRole("navigation", {name:"Dashboard sections"});
  async function chooseSection(name) {
    const link = nav.getByRole("link", {name,exact:true});
    if(!await link.isVisible())await page.getByRole("button",{name:"Sections",exact:true}).click();
    const hash = await link.getAttribute("href");
    await link.click();
    await page.waitForFunction(hash=>location.hash===hash && document.querySelector("#operator-nav a[aria-current='location']")?.hash===hash, hash);
    // The menu closes after choosing a section. Assert the same link's
    // selected state by its fragment even when it is no longer visible.
    return page.locator('#operator-nav a[href=' + JSON.stringify(hash) + ']');
  }
  const panel = page.getByRole("region", { name: "Model endpoints" });
  const button = name => panel.getByRole("button", { name, exact: true });
  const model = panel.getByRole("combobox", { name: /^(Live model|Listed model candidate)$/ });
  const provider = panel.getByRole("combobox", { name: "Provider", exact: true });
  const url = panel.getByLabel("Server URL"), context = panel.getByLabel("Context limit (tokens)", { exact: true });
  const status = panel.locator("#first-endpoint-status");
  const checkStatus = panel.locator("#first-endpoint-discovery-status");
  const remove = button(`Remove ${endpoint.alias}`);
  const aliasField = panel.getByLabel("Model alias");
  assert.equal(firstStatus.first_alias, phase === "save" ? (fixture.preferred_alias ?? null) : null,
    "preference is exposed only while the managed configuration is empty");
  if (phase === "save") {
    // Empty first run opens the endpoint setup directly; the same section
    // can also be reached deliberately through the compact navigation.
    await panel.getByText(/Local discovery checks/).waitFor();
    const link = await chooseSection("Model endpoints");
    assert.equal(await link.count(), 1, "endpoint setup needs a sidebar destination");
    await page.waitForFunction(() => location.hash === "#first-endpoint-heading"
      && document.querySelector('#operator-nav [aria-current="location"]')?.hash === location.hash);
    assert.equal(await link.getAttribute("aria-current"), "location");
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 390);

    await button("Check live models").click();
    await page.waitForFunction(() => document.activeElement?.id === "first-endpoint-url");
    await url.fill(endpoint.base_url);
    await provider.selectOption("openai");
    const cloudKey = panel.getByLabel("OpenAI API key");
    const fixtureKey = variant => ["sk", "fixture", variant, "not-an-api-key"].join("-");
    await cloudKey.fill(fixtureKey("only"));
    const consent = panel.getByRole("checkbox", { name: /allow one potentially billed OpenAI text chat check/i });
    const cloudModel = "gpt-4.1-mini";
    const cloudRequests = [];
    await page.route(`${path}**`, async route => {
      if (route.request().method() !== "POST") return route.continue();
      cloudRequests.push(route.request().postDataJSON());
      if (route.request().url() === discovery) return route.fulfill({ json: { live: true, healthy: true,
        models: [{ id: cloudModel, context_limit: 8192 }, { id: "gpt-4o-mini", context_limit: 8192 }] } });
      // A valid save may need more than 20 seconds of sequential checks.
      await new Promise(resolve => setTimeout(resolve, 21000));
      return route.fulfill({ status: 400, json: { error: "Synthetic save refusal" } });
    });
    await button("Check live models").click();
    await model.selectOption(cloudModel);
    assert.equal(await consent.count(), 1, "a cloud save needs separate cost consent");
    assert.ok(await consent.isVisible());
    assert.equal(await consent.isChecked(), false);
    assert.ok(await button("Save endpoint").isDisabled());
    await checkStatus.getByText(/not.*verif/i).waitFor();
    const poll = await page.waitForResponse(response => response.url() === `${origin}/dashboard/status`);
    assert.ok(poll.ok());
    assert.equal(cloudRequests.length, 1, "discovery and a real polling interval do not request verification");
    assert.equal(cloudRequests[0].probe, undefined);
    assert.equal(cloudRequests[0].allow_billed_chat_check, undefined);
    await consent.check();
    await model.selectOption("gpt-4o-mini");
    assert.equal(await consent.isChecked(), false);
    await consent.check();
    await cloudKey.fill(fixtureKey("changed"));
    await button("Check live models").click();
    await model.selectOption(cloudModel);
    assert.equal(await consent.isChecked(), false);
    await consent.check();
    await button("Save endpoint").click();
    await status.getByText("Synthetic save refusal", { exact: true }).waitFor({ timeout: 27000 });
    assert.equal(cloudRequests.length, 3);
    assert.deepEqual(cloudRequests[2], { alias: "gpt-4-1-mini", provider: "openai", base_url: "https://api.openai.com/v1",
      api_key: fixtureKey("changed"), model: cloudModel, context_limit: 8192, lanes: 4,
      allow_billed_chat_check: true });
    assert.equal(await consent.isChecked(), false, "consent only covers one save attempt");
    await page.unroute(`${path}**`);
    await provider.selectOption("local");
    assert.equal(await url.inputValue(), endpoint.base_url, "keep the local URL when switching provider and back");
    assert.equal(await panel.locator("#first-endpoint-api-key").inputValue(), "", "clear the cloud key when switching away");
    await panel.getByText(/local aliases.*non-streaming text chat/i).waitFor();

    const second = "z-other-fixture";
    await page.route(discovery, route => route.fulfill({ json: { live: true, healthy: true,
      models: [{ id: endpoint.model, context_limit: endpoint.context_limit }, { id: second }] } }));
    await button("Check live models").click();
    await model.locator(`option[value="${second}"]`).waitFor({ state: "attached" });
    assert.equal(await model.inputValue(), "", "multiple models require an explicit choice");
    assert.ok(await button("Save endpoint").isDisabled());
    await model.selectOption(second);
    assert.equal(await context.inputValue(), "");
    assert.equal(await aliasField.inputValue(), fixture.preferred_alias ?? second,
      "the optional first alias applies only to the first local endpoint");
    await aliasField.fill("operator-choice");
    await model.selectOption(endpoint.model);
    assert.equal(await aliasField.inputValue(), "operator-choice", "do not overwrite an operator edit");
    await aliasField.fill("");
    await model.selectOption(second);
    assert.equal(await aliasField.inputValue(), fixture.preferred_alias ?? second);
    await model.selectOption(endpoint.model);
    assert.equal(await context.inputValue(), String(endpoint.context_limit));
    // A prior model's reported maximum must never carry over to an unlabeled
    // model; the operator must supply a tested context for that model.
    await model.selectOption(second);
    assert.equal(await context.inputValue(), "");
    assert.equal(await context.evaluate(input => input.checkValidity()), false);
    await model.selectOption(endpoint.model);
    assert.equal(await context.inputValue(), String(endpoint.context_limit));
    await page.unroute(discovery);
    await url.fill(`${endpoint.base_url}/changed`);
    assert.equal(await panel.locator("#first-endpoint-model").inputValue(), "", "editing the URL invalidates the selection");
    assert.ok(await button("Save endpoint").isHidden());
    await url.fill(endpoint.base_url);
    const discover = async () => {
      await button("Check live models").click();
      await checkStatus.getByText(/1 chat model candidate found.*not.*verif/i).waitFor();
      await model.selectOption(endpoint.model);
      await context.fill(String(endpoint.context_limit));
    };
    await discover();

    let releaseProbe, observeProbe;
    const holdProbe = new Promise(resolve => { releaseProbe = resolve; });
    const probeSent = new Promise(resolve => { observeProbe = resolve; });
    await page.route(discovery, async route => {
      observeProbe();
      await holdProbe;
      await route.fulfill({ json: { healthy: false, live: false, models: [], capabilities: null } });
    });
    await button("Probe capabilities").click();
    await probeSent;
    try {
      assert.ok(await button("Save endpoint").isDisabled());
      assert.ok(await button("Check live models").isDisabled());
    } finally { releaseProbe(); }
    await checkStatus.getByText(/No live model to probe/).waitFor();
    assert.equal(await panel.locator("#first-endpoint-model").inputValue(), "");
    assert.equal(await context.inputValue(), "");
    await page.unroute(discovery);
    await discover();
    await panel.getByLabel("Model alias").fill(endpoint.alias);
    assert.ok(await panel.getByLabel("Also enable automatic model selection").isChecked());

    // Drop only the save acknowledgement, after the real config write.
    let written, posts = 0;
    await page.route(path, async route => {
      if (route.request().method() !== "POST") return route.continue();
      posts++;
      assert.deepEqual(route.request().postDataJSON(), { ...endpoint, provider: "local", lanes: 1, enable_auto: true });
      assert.ok(await url.isDisabled(), "edit controls must be locked during save");
      written = (await route.fetch()).status();
      await route.abort();
    });
    await button("Save endpoint").click();
    await status.getByText(/Could not confirm the save.*latest read shows.*listed/i).waitFor();
    assert.equal(written, 201);
    assert.equal(posts, 1);
    await page.unroute(path);
    await page.reload();
    await panel.getByText(/restart required/i).waitFor();
    assert.ok(await panel.getByRole("heading", { name: "Connect a local client" }).isHidden());

    let deletes = 0;
    await page.route(path, route => {
      if (route.request().method() !== "DELETE") return route.continue();
      deletes++;
      return route.abort(); // write never reaches the server
    });
    page.once("dialog", dialog => dialog.dismiss());
    await remove.click();
    assert.equal(deletes, 0);
    page.once("dialog", dialog => dialog.accept());
    await remove.click();
    await status.getByText(/still saved/i).waitFor();
    assert.equal(deletes, 1);
    assert.ok(await remove.isDisabled());
    await button("Refresh endpoints").click();
    await page.waitForFunction(() => !document.querySelector("#first-endpoint-list button")?.disabled);
    assert.ok(await remove.isEnabled());
    await page.unroute(path);
  } else {
    assert.equal(phase, "active");
    await page.getByText("Connected", { exact: true }).waitFor();
    await chooseSection("Model endpoints");
    await page.getByText(endpoint.alias, { exact: true }).first().waitFor();
    await remove.waitFor();
    await panel.getByText(/match the running configuration/i).waitFor();
    // A configured Router must use its normal model-derived suggestion even
    // when the optional first-run environment preference is still present.
    await url.fill(endpoint.base_url);
    await page.route(discovery, route => route.fulfill({ json: { live: true, healthy: true,
      models: [{ id: "configured-fixture-model", context_limit: 8192 }] } }));
    await button("Check live models").click();
    await page.waitForFunction(() => document.getElementById("first-endpoint-alias").value === "configured-fixture-model");
    assert.equal(await aliasField.inputValue(), "configured-fixture-model");
    await page.unroute(discovery);
    await url.fill("");
    await panel.getByRole("heading", { name: "Connect a local client" }).waitFor();
    assert.equal(await panel.locator("#first-endpoint-client-url").textContent(), fixture.client_base_url);
    assert.equal(await panel.getByText(/restart required/i).count(), 0);
    const autoHealth = panel.locator("#first-endpoint-auto-health");
    await autoHealth.getByText(/Latest capacity: 1 available, 0 busy, 0 unavailable/).waitFor();
    const dashboardStatus = `${origin}/dashboard/status`;
    const autoContext = panel.getByLabel("Auto context limit (tokens)");
    const savedContext = await autoContext.inputValue();
    await autoContext.fill("4096");
    for (const width of [390, 1280]) {
      await page.setViewportSize({width, height: 800});
      let prompt = "";
      page.once("dialog", async dialog => { prompt = dialog.message(); await dialog.dismiss(); });
      await button("Refresh endpoints").click();
      assert.match(prompt, /discard unsaved/i, "refresh should not discard an auto draft without asking");
      assert.equal(await autoContext.inputValue(), "4096");
    }
    await page.setViewportSize({width:390, height:740});
    page.once("dialog", dialog => dialog.accept());
    const refreshed = page.waitForResponse(response => response.url() === path && response.request().method() === "GET");
    await button("Refresh endpoints").click();
    await refreshed;
    await page.waitForFunction(value => document.getElementById("first-endpoint-auto-context").value === value, savedContext);
    await autoContext.fill("4096");
    await page.route(dashboardStatus, async route => {
      const response = await route.fetch();
      const data = await response.json();
      assert.equal(data.active_auto.available, 1);
      data.active_auto.available = 0;
      data.active_auto.unavailable = 1;
      await route.fulfill({ response, json: data });
    });
    await autoHealth.getByText(/Latest capacity: 0 available, 0 busy, 1 unavailable/).waitFor();
    assert.equal(await autoContext.inputValue(), "4096", "status polling preserves unsaved settings");
    await page.unroute(dashboardStatus);
    await page.route(dashboardStatus, route => route.fulfill({status: 503}));
    await page.getByRole("button", {name: "Refresh", exact: true}).click();
    await autoHealth.getByText(/Last known capacity: 0 available, 0 busy, 1 unavailable/).waitFor();
    await page.unroute(dashboardStatus);
    await page.getByRole("button", {name: "Retry", exact: true}).click();
    await autoHealth.getByText(/Latest capacity: 1 available, 0 busy, 0 unavailable/).waitFor();
    await autoContext.fill(savedContext);
    await panel.getByLabel(/Offer auto to the setup client/).uncheck();
    await panel.getByRole("button", { name: "Save auto settings" }).click();
    await panel.locator("#first-endpoint-activation").getByText(/restart required/i).waitFor();
    await panel.getByLabel(/Offer auto to the setup client/).check();
    await panel.getByRole("button", { name: "Save auto settings" }).click();
    await panel.getByText(/match the running configuration/i).waitFor();
    await panel.getByText("Vela routing preference", { exact: true }).click();
    await panel.getByLabel("Vela port", { exact: true }).fill(String(fixture.vela_port));
    await panel.getByLabel("Test text", { exact: true }).fill("Write a fixture haiku about the ocean.");
    await panel.getByRole("button", { name: "Send test text to local Vela" }).click();
    await panel.locator("#first-endpoint-vela-result").getByText(/Writing .*confidence/).waitFor();
    await panel.getByLabel("Allow Vela to classify auto requests").check();
    await panel.getByLabel("Writing preference", { exact: true }).selectOption(endpoint.alias);
    let crossPrompt = "";
    page.once("dialog", async dialog => { crossPrompt = dialog.message(); await dialog.dismiss(); });
    await panel.getByRole("button", { name: "Save auto settings" }).click();
    assert.match(crossPrompt, /discard unsaved/i, "saving auto must not erase an unsaved Vela preference");
    assert.ok(await panel.getByLabel("Allow Vela to classify auto requests").isChecked());
    assert.equal(await panel.getByLabel("Writing preference", { exact: true }).inputValue(), endpoint.alias);
    await autoContext.fill("4096");
    crossPrompt = "";
    page.once("dialog", async dialog => { crossPrompt = dialog.message(); await dialog.dismiss(); });
    await panel.getByRole("button", { name: "Save Vela settings" }).click();
    assert.match(crossPrompt, /discard unsaved/i, "saving Vela must not erase an unsaved auto setting");
    assert.equal(await autoContext.inputValue(), "4096");
    await autoContext.fill(savedContext);
    await panel.getByRole("button", { name: "Save Vela settings" }).click();
    await panel.locator("#first-endpoint-vela-status").getByText(/Restart Router/).waitFor();
    await panel.getByLabel("Allow Vela to classify auto requests").uncheck();
    await panel.getByRole("button", { name: "Save Vela settings" }).click();
    await panel.locator("#first-endpoint-vela-status").getByText("Vela preference is off.", { exact: true }).waitFor();
    await chooseSection("Request telemetry");
    const search = page.getByRole("searchbox", { name: "Search recent events" });
    const telemetry = page.getByRole("region", { name: "Live request telemetry" });
    await search.fill("no-such-request-fixture");
    await telemetry.getByText(/No events .* match your search/).waitFor();
    await search.fill(fixture.request_id);
    const events = telemetry.getByRole("listitem");
    await events.filter({ hasText: "terminal" }).waitFor();
    assert.ok(await events.count() > 1);
    for (const event of await events.all()) assert.equal(await event.locator("code").innerText(), fixture.request_id);

    let releasePoll, observePoll, reads = 0;
    const holdPoll = new Promise(resolve => { releasePoll = resolve; });
    const firstPoll = new Promise(resolve => { observePoll = resolve; });
    await page.route(`${origin}/dashboard/status`, async route => {
      reads++;
      observePoll();
      await holdPoll;
      await route.continue();
    });
    await firstPoll;
    try {
      await page.waitForTimeout(5200); // cross a second real poll tick
      assert.equal(reads, 1, "a read still in flight must not be replaced by another poll");
      assert.equal(await page.getByText("Connected", { exact: true }).count(), 1, "background reads must not flash Loading");
    } finally {
      releasePoll();
      await page.unrouteAll({ behavior: "wait" });
    }
  }
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
