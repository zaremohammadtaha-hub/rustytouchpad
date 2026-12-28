import json
import time

from playwright.sync_api import sync_playwright

X64 = "27f667f3a70d6f07130a0b37d80ce03f9a7bd0b2b49464e9953bdd200d6ca219"
ARM = "f8b16625691a1368162d32e913aaf881dea697d73b7e0bfaedea98328e350319"

FETCH = """async (sha) => {
    const r = await fetch('/ui/files/' + sha, {headers: {'Accept': 'application/json', 'X-Tool': 'vt-ui-main'}});
    return {status: r.status, body: await r.text()};
}"""


def summarize(sha, res):
    print("FILE", sha, "http", res["status"], flush=True)
    if res["status"] != 200:
        print("  body:", res["body"][:300].replace("\n", " "), flush=True)
        return False
    d = json.loads(res["body"]).get("data", {})
    a = d.get("attributes", {})
    for k in ("meaningful_name", "names", "type_description", "size", "times_submitted", "first_submission_date", "last_submission_date", "last_analysis_date", "unique_sources", "reputation"):
        if k in a:
            print("  %s = %s" % (k, a[k]), flush=True)
    print("  last_analysis_stats =", json.dumps(a.get("last_analysis_stats")), flush=True)
    results = a.get("last_analysis_results") or {}
    flagged = []
    for vendor, r in results.items():
        if r.get("category") not in ("undetected", "type-unsupported"):
            flagged.append("%s:%s(%s)" % (vendor, r.get("category"), r.get("result")))
    print("  flagged:", flagged, flush=True)
    print("  last_analysis_results count =", len(results), flush=True)
    print("  sandbox_verdicts =", json.dumps(a.get("sandbox_verdicts"))[:500], flush=True)
    return bool(a.get("last_analysis_date")) and bool(results)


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
    page.on("response", lambda r: print("RESP", r.request.method, r.status, r.url[:150], flush=True) if "/ui/files/" + X64 in r.url and r.request.method == "GET" and "?" not in r.url else None)

    page.goto("https://www.virustotal.com/gui/home/upload", wait_until="domcontentloaded", timeout=120000)
    page.wait_for_timeout(5000)

    done = {"x64": False, "arm": False}
    for i in range(18):
        for key, sha in (("x64", X64), ("arm", ARM)):
            if done[key]:
                continue
            try:
                res = page.evaluate(FETCH, sha)
            except Exception as e:
                print("fetch err", key, repr(e), flush=True)
                continue
            if key == "x64":
                ok = summarize(sha, res)
                if ok:
                    done[key] = True
            else:
                if i == 0:
                    done[key] = summarize(sha, res)
        print("--- poll", i, "done:", done, flush=True)
        if all(done.values()):
            break
        if res is not None and res["status"] == 429:
            print("  (rate limited, waiting 30s)", flush=True)
            page.wait_for_timeout(30000)
        else:
            page.wait_for_timeout(15000)

    for name, sha in (("x64", X64), ("arm64", ARM)):
        try:
            page.goto(f"https://www.virustotal.com/gui/file/{sha}/detection", wait_until="domcontentloaded", timeout=120000)
            page.wait_for_timeout(10000)
            print("PAGE", name, "->", page.url, flush=True)
            page.screenshot(path=f"vt-final-{name}.png", full_page=True)
        except Exception as e:
            print("page err", name, repr(e), flush=True)

    browser.close()

print("LINKS:", flush=True)
print("x64   https://www.virustotal.com/gui/file/%s/detection" % X64, flush=True)
print("arm64 https://www.virustotal.com/gui/file/%s/detection" % ARM, flush=True)
