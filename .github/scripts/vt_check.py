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

URL_ID = "e4e5173d4e841c255d1fcf378bd2d8c97a683da4a781c02129ff01d4eea771d6"
X64 = "27f667f3a70d6f07130a0b37d80ce03f9a7bd0b2b49464e9953bdd200d6ca219"
ARM = "f8b16625691a1368162d32e913aaf881dea697d73b7e0bfaedea98328e350319"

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
            if "/ui/" in u and ("/files" in u or "/urls" in u or "analyses" in u):
                body = ""
                try:
                    body = r.text()[:300].replace("\n", " ")
                except Exception:
                    pass
                print("RESP", r.request.method, r.status, u[:160], body, flush=True)
        except Exception:
            pass

    page.on("response", on_response)

    def get_page(url, name):
        print("=== open", url, flush=True)
        try:
            page.goto(url, wait_until="domcontentloaded", timeout=120000)
            page.wait_for_timeout(9000)
            print("url:", page.url, flush=True)
            print("TEXT:", page.evaluate(DEEP_TEXT)[:1500], flush=True)
            page.screenshot(path=f"vt-check-{name}.png", full_page=True)
        except Exception as e:
            print("open err", name, repr(e), flush=True)

    get_page(f"https://www.virustotal.com/gui/file/{X64}/detection", "x64-file")
    get_page(f"https://www.virustotal.com/gui/file/{ARM}/detection", "arm64-file")
    get_page(f"https://www.virustotal.com/gui/url/{URL_ID}/details", "url-details")

    for sha in (X64, ARM):
        try:
            res = page.evaluate(
                """async (sha) => {
                    const r = await fetch('/ui/files/' + sha, {headers: {'Accept': 'application/json', 'X-Tool': 'vt-ui-main'}});
                    return {status: r.status, body: (await r.text()).slice(0, 4000)};
                }""",
                sha,
            )
            print("FILE_STATUS", sha[:12], "->", res["status"], res["body"][:900].replace("\n", " "), flush=True)
        except Exception as e:
            print("file_status err", e, flush=True)
    browser.close()
