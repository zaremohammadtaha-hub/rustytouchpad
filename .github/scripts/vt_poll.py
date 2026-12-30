import json

from playwright.sync_api import sync_playwright

X64 = "40b7cacd10ceaec2e55f45e1da35600c2e208bfee43e82caa8a9e5cbf29a61d4"
LINK = "https://www.virustotal.com/gui/file/%s/detection" % X64
FETCH = """async (sha) => {
    const r = await fetch('/ui/files/' + sha, {headers: {'Accept': 'application/json', 'X-Tool': 'vt-ui-main'}});
    return {status: r.status, body: await r.text()};
}"""


def summarize(res):
    print("FILE", X64, "http", res["status"], flush=True)
    if res["status"] != 200:
        print("  body:", res["body"][:300].replace("\n", " "), flush=True)
        return False
    d = json.loads(res["body"]).get("data", {})
    a = d.get("attributes", {})
    for k in (
        "meaningful_name",
        "names",
        "type_description",
        "size",
        "times_submitted",
        "first_submission_date",
        "last_submission_date",
        "last_analysis_date",
        "unique_sources",
        "reputation",
    ):
        if k in a:
            print("  %s = %s" % (k, str(a[k])[:200]), flush=True)
    print("  last_analysis_stats =", json.dumps(a.get("last_analysis_stats")), flush=True)
    results = a.get("last_analysis_results") or {}
    flagged = []
    for vendor, r in results.items():
        if r.get("category") not in ("undetected", "type-unsupported"):
            flagged.append("%s:%s(%s)" % (vendor, r.get("category"), r.get("result")))
    print("  flagged:", flagged, flush=True)
    print("  last_analysis_results count =", len(results), flush=True)
    stats = a.get("last_analysis_stats") or {}
    total = sum(stats.get(k, 0) for k in ("harmless", "malicious", "suspicious", "undetected", "type-unsupported"))
    return bool(a.get("last_analysis_date")) and len(results) > 0 and total > 0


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
    page.goto("https://www.virustotal.com/gui/home/upload", wait_until="domcontentloaded", timeout=120000)
    page.wait_for_timeout(5000)
    ready = False
    for i in range(28):
        try:
            res = page.evaluate(FETCH, X64)
        except Exception as e:
            print("fetch err", repr(e), flush=True)
            res = {"status": 0, "body": ""}
        if summarize(res):
            ready = True
            break
        if res["status"] == 429:
            print("  (rate limited, waiting 30s)", flush=True)
            page.wait_for_timeout(30000)
        else:
            page.wait_for_timeout(15000)
    try:
        page.goto(LINK, wait_until="domcontentloaded", timeout=120000)
        page.wait_for_timeout(10000)
        page.screenshot(path="vt-final-x64.png", full_page=True)
    except Exception as e:
        print("page err", repr(e), flush=True)
    browser.close()

print("READY" if ready else "NOT READY", flush=True)
print("x64", LINK, flush=True)
