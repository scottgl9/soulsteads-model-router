import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const [origin, phase] = process.argv.slice(2);
const fixture = JSON.parse(readFileSync(0, "utf8"));
const { chromium } = await import(process.env.SOULSTEADS_PLAYWRIGHT_MODULE
  ? pathToFileURL(process.env.SOULSTEADS_PLAYWRIGHT_MODULE).href : "playwright");
const browser = await chromium.launch({executablePath: process.env.SOULSTEADS_CHROMIUM, chromiumSandbox: true});
const focused = process.env.SOULSTEADS_LAYOUT_MODE !== "baseline";
const sizes = [{width:411,height:814},{width:749,height:654},{width:1280,height:800}];
const screenshots = process.env.SOULSTEADS_LAYOUT_SCREENSHOTS;
const page = await browser.newPage({viewport:sizes[0]});
page.setDefaultTimeout(10000);
const errors=[];
page.on("pageerror", error=>errors.push(error.message));
const nav = page.getByRole("navigation",{name:"Dashboard sections"});
const link = label=>nav.getByRole("link",{name:label,exact:true});
const toggle = page.getByRole("button",{name:"Sections",exact:true});
async function navigate(label, hash) {
  const item=link(label);
  if (focused && !await item.isVisible()) await toggle.click();
  if (focused) {
    await item.focus();
    await page.keyboard.press("Enter");
  } else {
    await item.click();
  }
  await page.waitForFunction(hash=>location.hash===hash && document.querySelector("#operator-nav a[aria-current='location']")?.hash===hash,hash);
  if (focused) {
    assert.equal(await page.locator(hash).evaluate(el=>el===document.activeElement),true,"keyboard navigation focuses the displayed heading");
    if(await toggle.isVisible()) assert.equal(await toggle.getAttribute("aria-expanded"),"false");
  }
}
async function capture(name, dimensions, checkLayout=true) {
  await page.setViewportSize(dimensions);
  await page.evaluate(()=>window.scrollTo(0,0));
  await page.waitForTimeout(100);
  if (checkLayout && focused) {
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),`${name} overflows at ${dimensions.width}`);
    if (name !== "enrollment") {
      const status=await page.locator("#connection-state").boundingBox();
      assert.ok(status && status.y>=0 && status.y+status.height<=dimensions.height,"connection status must be available at top");
      if(dimensions.width<980) {
        assert.ok(await toggle.isVisible());
        assert.equal(await toggle.getAttribute("aria-expanded"),"false");
        assert.equal(await nav.isVisible(),false);
      } else {
        assert.ok(await nav.isVisible());
        const side=await nav.boundingBox(), content=await page.locator("main").boundingBox();
        assert.ok(side.x+side.width<content.x,"desktop uses left rail and right content");
      }
    }
  }
  if (focused && name === "endpoint-first-run") {
    const bounds = await page.getByRole("region",{name:"Model endpoints"}).getByLabel("Server URL").boundingBox();
    assert.ok(bounds, "first endpoint server input has layout bounds");
    console.log(`First endpoint URL at ${dimensions.width}x${dimensions.height}: ${JSON.stringify(bounds)}`);
  }
  if(screenshots)await page.screenshot({path:join(screenshots,`${name}-${dimensions.width}x${dimensions.height}.png`)});
}
try {
  await page.goto(origin+"/dashboard");
  await page.locator("#operator-fields:enabled").waitFor();
  if (await page.getByLabel("Sign-in method").isVisible()) {
    await page.getByLabel("Sign-in method").selectOption("password");
  } else {
    assert.equal(await page.locator("#operator-method").inputValue(), "password",
      "a password-only account is already on the password form");
  }
  if(phase==="save"){
    for(const dimensions of sizes)await capture("enrollment",dimensions);
    await page.setViewportSize(sizes[0]);
    await page.getByLabel("One-time enrollment code").fill(fixture.code);
  }
  await page.getByLabel("Username").fill(fixture.username);
  await page.getByLabel("Password",{exact:true}).fill(fixture.password);
  await page.getByRole("button",{name:phase==="save"?"Create account":"Sign in",exact:true}).click();
  await page.getByText("Connected",{exact:true}).waitFor();
  const panel=page.getByRole("region",{name:"Model endpoints"});
  if (phase === "pool-edit" || phase === "pool-active") {
    await page.setViewportSize(sizes[2]);
    await page.locator("#auto-nav").waitFor();
    await navigate("Auto mode", "#auto-heading");
    const auto = page.locator("#auto-panel");
    const first = auto.getByLabel("Include local-1 in Auto");
    const second = auto.getByLabel("Include local-2 in Auto");
    await first.waitFor();
    const editing = phase === "pool-edit";
    assert.equal(await first.isChecked(), !editing);
    assert.equal(await second.isChecked(), editing);
    const direct = auto.locator(".auto-member").filter({hasText: "Reserved for direct requests"});
    await direct.getByText(editing ? "setup-local-1" : "setup-local-2", {exact:true}).waitFor();
    await auto.locator("#auto-saved-state").getByText(/No restart pending/).waitFor();
    const context = auto.getByLabel("Auto context limit (tokens)", {exact:true});
    assert.equal(await context.inputValue(), editing ? "8192" : "4096");
    if (editing) {
      await auto.getByRole("button", {name:"Configure Auto"}).click();
      await first.check();
      await second.uncheck();
      await context.fill("4096");
      assert.match(await auto.locator("#auto-effect").innerText(), /After restart · 1 of 2 local endpoints/);
      assert.ok(await auto.locator("#auto-dirty").isVisible());
      await auto.getByRole("button", {name:"Save auto settings"}).click();
      await auto.locator("#auto-saved-state").getByText(/Restart required/).waitFor();
      assert.ok(await first.isChecked() && !await second.isChecked());
      assert.ok(!await auto.locator("#auto-dirty").isVisible());
      assert.match(await direct.innerText(), /setup-local-1/, "live assignments stay until restart");
    }
    for (const dimensions of sizes) await capture(phase, dimensions);
    await context.fill("512");
    if (editing) {
      // A session expiring during an edit must not leave a stale console behind.
      await page.route(origin + "/dashboard/status", route => route.fulfill({status:401}));
      await page.route(origin + "/dashboard", route => route.fulfill({body:"Sign-in page", contentType:"text/plain"}));
      await page.locator("#refresh-button").click();
      await page.getByText("Sign-in page", {exact:true}).waitFor();
    } else {
      const dialogs = [];
      page.on("dialog", async dialog => {
        dialogs.push(dialog.type());
        if (dialogs.length === 1) await dialog.dismiss();
        else await dialog.accept();
      });
      await page.locator("#signout-button").click();
      assert.equal(await context.inputValue(), "512", "cancelled sign-out preserves the draft");
      await page.locator("#signout-button").click();
      await page.locator("#operator-fields:enabled").waitFor();
      assert.deepEqual(dialogs, ["confirm", "confirm"], "no second unload prompt after sign-out");
    }
  } else if(phase==="save") {
    await navigate("Model endpoints","#first-endpoint-heading");
    await panel.getByText(/Local discovery checks/).waitFor();
    if (focused) {
      assert.equal(await page.locator("#routes").isVisible(),false);
      assert.equal(await page.locator("#first-endpoint-list").count(),1);
      assert.ok(await panel.getByRole("heading",{name:"Saved endpoints",exact:true}).isVisible());
      assert.ok(await panel.getByText("No saved endpoints yet.",{exact:true}).isVisible());
      assert.equal(await panel.locator("#first-endpoint-auto-form").isVisible(),false);
      assert.equal(await panel.locator("#first-endpoint-vela").isVisible(),false);
      assert.doesNotMatch(await page.locator(".masthead .subtitle").innerText(),/read-only/i);
      const steps = panel.getByRole("list",{name:"Endpoint configuration steps"});
      for (const label of ["Connect server","Choose model","Verify & save"]) {
        assert.ok(await steps.getByText(label,{exact:true}).isVisible());
      }
      assert.equal(await steps.locator('[aria-current="step"]').count(),1);
    }
    for(const dimensions of sizes)await capture("endpoint-first-run",dimensions);
    await page.setViewportSize(sizes[0]);
    if (focused) {
      const url = await panel.getByLabel("Server URL").boundingBox();
      assert.ok(url && url.y >= 0 && url.y + url.height <= sizes[0].height,
        `the first model server input is in reach at the folded viewport: ${JSON.stringify(url)}`);
      // Preserve explicit extra space on every platform without assuming
      // the local font metrics are identical to every hosted browser.
      assert.ok(sizes[0].height - url.y - url.height >= 32,
        `the first model server input needs breathing room for platform font differences: ${JSON.stringify(url)}`);
    }
    const serverUrl = panel.getByLabel("Server URL");
    await serverUrl.fill(fixture.endpoint.base_url);
    if (focused) {
      // A resize must not steal focus from an unrelated, visible draft.
      await serverUrl.focus();
      for (const dimensions of [sizes[2], sizes[0]]) {
        await page.setViewportSize(dimensions);
        await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
        assert.equal(await serverUrl.evaluate(el => el === document.activeElement), true);
        assert.equal(await serverUrl.inputValue(), fixture.endpoint.base_url);
      }
    }
    await panel.getByRole("button",{name:"Check live models",exact:true}).click();
    await panel.getByText(/1 chat model candidate found.*not.*verif/i).waitFor();
    await panel.getByRole("combobox",{name:/Listed model candidate|Live model/}).selectOption(fixture.endpoint.model);
    await panel.getByLabel("Context limit (tokens)", { exact: true }).fill(String(fixture.endpoint.context_limit));
    await panel.getByLabel("Model alias").fill(fixture.endpoint.alias);
    if(focused){
      const auto = panel.getByLabel("Also enable automatic model selection");
      assert.ok(await auto.isChecked());
      const box = await auto.boundingBox();
      assert.ok(box.width<=28 && box.height<=28, "use a native-size checkbox with a larger label target");
      assert.ok((await auto.locator("..").boundingBox()).height>=44);
    }
    if(focused)assert.equal(await panel.getByRole("list",{name:"Endpoint configuration steps"}).locator('[aria-current="step"]').count(),1);
    await panel.getByRole("button",{name:"Save endpoint",exact:true}).click();
    await panel.getByText(/layout-chat saved/i).waitFor();
    await panel.getByText(/restart required/i).waitFor();
    for(const dimensions of sizes)await capture("endpoint-staged",dimensions);
  } else {
    assert.equal(phase,"active");
    await navigate("Overview","#overview-heading");
    await page.locator("#summary").getByText("Eligible now").waitFor();
    if(focused){
      assert.equal(await page.locator("#routes").isVisible(),false);
      assert.equal(await page.locator("#telemetry-filter").isVisible(),false);
      await page.locator("#overview-route-list").getByText("setup-layout-chat", {exact:true}).waitFor();
    }
    for(const dimensions of sizes)await capture("overview",dimensions);
    if (focused) {
      await navigate("Auto mode","#auto-heading");
      const auto = page.locator("#auto-panel");
      await auto.locator("#auto-state").getByText("Enabled", {exact:true}).waitFor();
      assert.match(await auto.locator("#auto-result").innerText(), /1 of 1 pool route available/);
      assert.equal(await auto.locator("#auto-client option").count(), 2);
      await auto.getByLabel("Client grant").selectOption("setup-client");
      for(const dimensions of sizes)await capture("auto",dimensions);
      const history = auto.locator("#auto-observations");
      await history.getByText("Why this model?").click();
      assert.match(await history.innerText(), /Only eligible route/);
      assert.doesNotMatch(await history.innerText(), /Hi fixture/);
      const trace = history.getByRole("button", {name:"Trace request"});
      assert.equal(await trace.getAttribute("data-event-id"), fixture.request_id);
      await trace.click();
      const timeline = page.locator("#request-trace");
      await timeline.getByText(fixture.request_id, {exact:true}).waitFor();
      assert.ok(await timeline.locator("li").count() >= 2);
      await timeline.getByRole("button", {name:"Close timeline"}).click();
      await navigate("Auto mode","#auto-heading");
      await auto.getByLabel("Request tokens").fill("100000");
      assert.match(await auto.locator("#auto-members").innerText(), /Above the Auto context limit/);
      await auto.getByRole("button",{name:"Reset preview"}).click();
      await auto.getByLabel("Streaming", {exact:true}).check();
      assert.match(await auto.locator("#auto-members").innerText(), /Streaming off for Auto/);
      await auto.getByLabel("Streaming", {exact:true}).uncheck();
      await auto.getByLabel("Tool calls", {exact:true}).check();
      assert.match(await auto.locator("#auto-members").innerText(), /Tool calls off for Auto/);
      await auto.getByRole("button",{name:"Reset preview"}).click();
      await auto.getByRole("button",{name:"Configure Auto"}).click();
      await auto.getByLabel("Include layout-chat in Auto").uncheck();
      assert.equal(await auto.locator("#auto-save").isDisabled(), true);
      assert.match(await auto.locator("#auto-effect").innerText(), /at least one local endpoint/);
      await auto.getByRole("button",{name:"Include all local endpoints"}).click();
      assert.equal(await auto.locator("#auto-save").isEnabled(), true);
      const context = page.locator("#first-endpoint-auto-context");
      await context.fill("100000");
      assert.equal(await auto.locator("#auto-save").isDisabled(), true);
      assert.match(await auto.locator("#auto-effect").innerText(), /No local endpoint fits/);
      await auto.locator("#auto-suggested").click();
      assert.equal(await context.inputValue(),String(fixture.endpoint.context_limit));
      await context.fill("4096");
      await navigate("Model endpoints","#first-endpoint-heading");
      assert.equal(await panel.locator("#first-endpoint-auto-context").inputValue(),"4096");
      await panel.getByRole("button",{name:"Undo Auto edits"}).click();
      assert.equal(await context.inputValue(),String(fixture.endpoint.context_limit));
      await navigate("Overview","#overview-heading");
      const lifetime = page.getByRole("button", {name:"Lifetime", exact:true});
      await lifetime.click();
      assert.equal(await lifetime.getAttribute("aria-pressed"), "true");
      assert.equal(await page.locator("#traffic progress").count(), 1);
      await page.getByRole("button", {name:"Show routes · Eligible now"}).click();
      assert.equal(await page.locator("#route-eligibility-filter").inputValue(), "eligible");
      await page.locator("#reset-routes").click();
      await page.keyboard.press("Control+k");
      const search = page.locator("#finder-input");
      await search.fill("setup-layout route");
      assert.equal(await page.locator("#finder-results button").count(), 1);
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("Enter");
      assert.match(await page.locator("#route-detail-content").innerText(), /setup-layout-chat/);
      await page.keyboard.press("/");
      assert.equal(await page.evaluate(() => document.activeElement.id), "route-filter");
      await page.keyboard.press("Control+k");
      await search.fill("alias layout-chat");
      await page.keyboard.press("Enter");
      assert.equal(await page.locator("#alias-filter").inputValue(), "layout-chat");
      await page.locator("#reset-aliases").click();

      const prefs = page.locator("#preferences-form");
      const chosen = {theme:"dark", density:"compact", layout:"rows", start:"auto", refresh:"0", limit:"10"};
      await page.locator("#open-preferences").click();
      for (const [name, value] of Object.entries(chosen)) {
        await prefs.locator("select[name=" + name + "]").selectOption(value);
      }
      await prefs.getByRole("button",{name:"Save preferences"}).click();
      const storage = () => page.evaluate(() => JSON.parse(localStorage.getItem("soulsteads.router.display.v1")));
      assert.deepEqual(await storage(), chosen, "only enumerated display options may be saved");
      await page.goto(origin + "/dashboard");
      await page.getByText("Connected", {exact:true}).waitFor();
      await page.locator("#auto-heading").waitFor();
      assert.equal(await page.locator("html").getAttribute("data-theme"), "dark");
      assert.equal(await page.locator("html").getAttribute("data-density"), "compact");
      assert.equal(await page.locator("#poll-label").innerText(), "Manual refresh");
      assert.equal(await page.locator("#routes").getAttribute("data-layout"), "rows");
      for (const dimensions of sizes) await capture("auto-dark", dimensions);
      await navigate("Routes", "#routes-heading");
      for (const dimensions of sizes) await capture("routes-dark", dimensions);
      await page.locator("#open-preferences").click();
      await prefs.getByRole("button", {name:"Restore defaults"}).click();
      await prefs.getByRole("button",{name:"Save preferences"}).click();
      assert.equal(await storage(), null);
      assert.equal(await page.locator("html").getAttribute("data-theme"), "light");
      assert.equal(await page.locator("#route-layout").inputValue(), "cards");
      await navigate("Overview","#overview-heading");
    }
    if (focused) {
      const focusAfterResize = [];
      // The CSS may hide a previously focused control before the media-query
      // event is delivered. Both directions must retain keyboard orientation.
      const routesLink = link("Routes");
      await routesLink.focus();
      assert.equal(await routesLink.evaluate(el => el === document.activeElement), true);
      await page.setViewportSize(sizes[0]);
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      focusAfterResize.push(await page.evaluate(() => document.activeElement.id || document.activeElement.tagName));
      await toggle.focus();
      await page.setViewportSize(sizes[2]);
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      focusAfterResize.push(await page.evaluate(() => document.activeElement.hash || document.activeElement.tagName));
      assert.deepEqual(focusAfterResize, ["section-toggle", "#overview-heading"], "resize keeps focus on the visible compact toggle or current desktop section");

      // Pointer activity outside navigation ends its focus context. An
      // intentional blur similarly must remain unfocused after resizing.
      await routesLink.focus();
      await page.locator(".workspace-crumb").click();
      const contentFocus = await page.evaluate(() => document.activeElement === document.querySelector("main"));
      assert.equal(contentFocus, true);
      await page.setViewportSize(sizes[0]);
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      assert.equal(await page.evaluate(() => document.activeElement === document.querySelector("main")), true);
      await toggle.focus();
      await toggle.evaluate(el => el.blur());
      assert.equal(await page.evaluate(() => document.activeElement === document.body), true);
      await page.setViewportSize(sizes[2]);
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      assert.equal(await page.evaluate(() => document.activeElement === document.body), true);
    }
    await page.setViewportSize(sizes[0]);
    if(focused){
      await toggle.click();
      assert.ok(await nav.isVisible());
      await page.keyboard.press("Escape");
      assert.equal(await toggle.getAttribute("aria-expanded"),"false");
      assert.equal(await toggle.evaluate(el=>el===document.activeElement),true);
    }
    await navigate("Routes","#routes-heading");
    const inspect=page.getByRole("button",{name:/Inspect .* route/}).first();
    await inspect.waitFor();
    if(focused)assert.equal(await page.locator("#alias-catalog").isVisible(),false);
    for(const dimensions of sizes)await capture("routes",dimensions);
    await page.setViewportSize(sizes[0]);
    await inspect.focus();
    await page.keyboard.press("Enter");
    await page.getByRole("button",{name:"Back to selected route"}).waitFor();
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    assert.equal(await inspect.evaluate(el=>el===document.activeElement),true);
    await navigate("Model aliases","#alias-heading");
    assert.ok(await page.locator("#alias-catalog").getByRole("heading",{name:fixture.endpoint.alias,exact:true}).isVisible());
    if(focused) {
      assert.equal(await page.locator("#routes").isVisible(),false);
      await page.goBack();
      await page.waitForFunction(()=>document.querySelector("#operator-nav [aria-current]")?.hash==="#routes-heading");
      assert.ok(await page.locator("#routes").isVisible());
    }
    await navigate("Model endpoints","#first-endpoint-heading");
    await panel.getByText(/match the running configuration/i).waitFor();
    for(const dimensions of sizes)await capture("endpoint-active",dimensions);
    await page.setViewportSize(sizes[0]);
    const remove=panel.getByRole("button",{name:"Remove "+fixture.endpoint.alias,exact:true});
    await remove.waitFor();
    page.once("dialog",dialog=>dialog.accept());
    await remove.click();
    // The setup client advertises auto. Removing the only eligible route
    // must explain the dependency and leave the saved config untouched.
    await panel.getByText(/add a compatible replacement or disable auto/i).waitFor();
    await panel.getByLabel("Offer auto to the setup client").uncheck();
    await panel.getByRole("button",{name:"Save auto settings",exact:true}).click();
    await panel.getByText(/restart required/i).waitFor();
    page.once("dialog",dialog=>dialog.accept());
    await remove.click();
    await panel.getByText(/layout-chat removed/i).waitFor();
    await panel.getByText(/restart required/i).waitFor();
  }
  assert.deepEqual(errors,[]);
} finally {await browser.close();}
