import re

from playwright.sync_api import sync_playwright

X64 = "40b7cacd10ceaec2e55f45e1da35600c2e208bfee43e82caa8a9e5cbf29a61d4"
LINK = "https://www.virustotal.com/gui/file/%s/detection" % X64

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
    page.goto(LINK, wait_until="domcontentloaded", timeout=120000)
    text = ""
    ready = False
    for i in range(24):
        page.wait_for_timeout(8000)
        try:
            text = page.evaluate(DEEP_TEXT)
        except Exception as e:
            print("text err", repr(e), flush=True)
            continue
        analysing = ("Analysing" in text) or ("Queued" in text) or ("Analyzing" in text)
        m = re.search(r"(\d+)\s*/\s*(\d+)", text[-5000:] if len(text) > 5000 else text)
        print("poll", i, "url ok len", len(text), "analysing", analysing, "ratio", m.group(0) if m else None, flush=True)
        if not analysing and m:
            ready = True
            break
        page.reload(wait_until="domcontentloaded", timeout=120000)
    # Save the complete report text so flagged vendors and counts can be read from the log.
    open("vt-report.txt", "w", encoding="utf-8").write(text)
    print("REPORT TEXT:", text[:7000], flush=True)
    try:
        page.screenshot(path="vt-report.png", full_page=True)
    except Exception as e:
        print("shot err", repr(e), flush=True)
    browser.close()

print("READY" if ready else "NOT READY", flush=True)
print("x64", LINK, flush=True)
