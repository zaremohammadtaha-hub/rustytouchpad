import hashlib
import json
import time

from playwright.sync_api import sync_playwright

DEEP_TEXT = """() => {
  const walk = (n) => {
    let s = '';
    if (n.nodeType === 3) return n.textContent;
    if (n.shadowRoot) s += walk(n.shadowRoot);
    if (n.childNodes) for (const c of n.childNodes) s += walk(c);
    return s + ' ';
  };
  return walk(document.body).replace(/\\s+/g, ' ').trim();
}"""

URL = "https://github.com/zaremohammadtaha-hub/rustytouchpad/releases/download/v0.4.0/rustytouchpad-0.4.0-x64.zip"
DIGEST = "27f667f3a70d6f07130a0b37d80ce03f9a7bd0b2b49464e9953bdd200d6ca219"

with sync_playwright() as p:
    try:
        browser = p.chromium.launch(
            channel="chrome",
            headless=False,
            ignore_default_args=["--enable-automation"],
            args=["--no-sandbox", "--disable-dev-shm-usage"],
        )
    except Exception as e:
        print("chrome fallback:", repr(e), flush=True)
        browser = p.chromium.launch(headless=False, args=["--no-sandbox", "--disable-dev-shm-usage"])
    ctx = browser.new_context(
        locale="en-US",
        viewport={"width": 1366, "height": 900},
        user_agent="Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    )
    ctx.add_init_script("Object.defineProperty(navigator, 'webdriver', {get: () => undefined});")
    page = ctx.new_page()

    def on_response(r):
        u = r.url
        try:
            if "/ui/" in u and (r.request.method != "GET" or r.status >= 400):
                body = ""
                try:
                    body = r.text()[:400].replace("\n", " ")
                except Exception:
                    pass
                print("RESP", r.request.method, r.status, u[:170], body, flush=True)
        except Exception as e:
            print("on_response err", e, flush=True)

    page.on("response", on_response)
    page.goto("https://www.virustotal.com/gui/home/upload", wait_until="domcontentloaded", timeout=120000)
    page.wait_for_timeout(6000)
    print("TEXT0:", page.evaluate(DEEP_TEXT)[:700], flush=True)

    # list inputs
    def dump_inputs(tag):
        ins = page.locator("input")
        print(tag, "inputs:", ins.count(), flush=True)
        for i in range(ins.count()):
            el = ins.nth(i)
            try:
                print(
                    "  input",
                    i,
                    "type=",
                    el.get_attribute("type"),
                    "id=",
                    el.get_attribute("id"),
                    "ph=",
                    el.get_attribute("placeholder"),
                    "aria=",
                    el.get_attribute("aria-label"),
                    "vis=",
                    el.is_visible(),
                    flush=True,
                )
            except Exception as e:
                print("  input", i, "err", e, flush=True)

    dump_inputs("before")
    # click the URL tab
    try:
        tab = page.get_by_role("tab", name="URL")
        if tab.count() == 0:
            tab = page.get_by_text("URL", exact=True)
        print("url tab count:", tab.count(), "visible:", tab.first.is_visible() if tab.count() else None, flush=True)
        tab.first.click(timeout=5000)
        page.wait_for_timeout(1500)
        print("clicked URL tab", flush=True)
    except Exception as e:
        print("URL tab click err", repr(e), flush=True)
    dump_inputs("after")
    page.screenshot(path="vt-url-01-tab.png", full_page=True)
    print("TEXT1:", page.evaluate(DEEP_TEXT)[:900], flush=True)

    # look for text/url inputs
    target = None
    for sel in ("input[type=url]", "input[type=text]", "input:not([type=file]):not([type=hidden])"):
        loc = page.locator(sel)
        for i in range(loc.count()):
            el = loc.nth(i)
            try:
                if el.is_visible():
                    target = el
                    break
            except Exception:
                pass
        if target is not None:
            print("using selector", sel, flush=True)
            break
    if target is not None:
        try:
            target.click()
            target.fill(URL)
            page.wait_for_timeout(800)
            page.screenshot(path="vt-url-02-filled.png", full_page=True)
            target.press("Enter")
            print("pressed Enter on URL input", flush=True)
        except Exception as e:
            print("fill/submit err", repr(e), flush=True)
    else:
        print("no visible url/text input found", flush=True)

    for step in range(30):
        page.wait_for_timeout(2000)
        u = page.url
        if step % 3 == 0 or "/gui/url/" in u or "/gui/file/" in u:
            print("t+", (step + 1) * 2, "url:", u, flush=True)
            print("  TEXT:", page.evaluate(DEEP_TEXT)[:500], flush=True)
        if "/gui/url/" in u or "/gui/file/" in u:
            break
    page.wait_for_timeout(4000)
    print("final url:", page.url, flush=True)
    print("FINAL TEXT:", page.evaluate(DEEP_TEXT)[:1200], flush=True)
    page.screenshot(path="vt-url-03-result.png", full_page=True)

    # check file status on VT for the x64 hash
    for i in range(4):
        try:
            res = page.evaluate(
                """async (sha) => {
                    const r = await fetch('/ui/files/' + sha, {headers: {'Accept': 'application/json', 'X-Tool': 'vt-ui-main'}});
                    return {status: r.status, body: (await r.text()).slice(0, 600)};
                }""",
                DIGEST,
            )
            print("file_status", i, "->", res["status"], res["body"][:400].replace("\n", " "), flush=True)
        except Exception as e:
            print("file_status err", e, flush=True)
        if i < 3:
            page.wait_for_timeout(15000)
    browser.close()
