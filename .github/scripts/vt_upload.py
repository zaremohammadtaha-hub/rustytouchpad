import glob
import hashlib
import os
import time

from playwright.sync_api import sync_playwright


def sha(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


files = sorted(glob.glob("dist/rustytouchpad-0.4.0-*.zip"))
files.sort(key=lambda p: ("x64" not in p, p))  # x64 first
print("files:", files, flush=True)

with sync_playwright() as p:
    browser = p.chromium.launch(headless=False, args=["--no-sandbox", "--disable-dev-shm-usage"])
    ctx = browser.new_context(
        locale="en-US",
        viewport={"width": 1366, "height": 900},
        user_agent="Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    )
    page = ctx.new_page()

    def on_response(r):
        u = r.url
        if "/ui/files" in u or "/ui/analyses" in u or "recaptcha" in u.lower() or "/ui/urls" in u:
            print("RESP", r.request.method, r.status, u[:220], flush=True)
            try:
                print("   BODY", r.text()[:300].replace("\n", " "), flush=True)
            except Exception as e:
                print("   BODY err", e, flush=True)

    page.on("response", on_response)
    page.on(
        "console",
        lambda m: print("CONSOLE", m.type, m.text[:200], flush=True)
        if m.type in ("error", "warning")
        else None,
    )
    page.on(
        "requestfailed",
        lambda r: print("REQFAIL", r.url[:160], r.failure, flush=True)
        if "/ui/" in r.url or "recaptcha" in r.url.lower()
        else None,
    )

    for path in files:
        name = os.path.basename(path)
        print("=== uploading", name, sha(path), flush=True)
        try:
            page.goto("https://www.virustotal.com/gui/home/upload", wait_until="domcontentloaded", timeout=120000)
            page.wait_for_timeout(8000)
            print("open url:", page.url, "title:", page.title(), flush=True)
            page.screenshot(path=f"vt-{name}-00-open.png", full_page=True)
            inputs = page.locator("input[type=file]")
            n = inputs.count()
            print("file inputs:", n, flush=True)
            target = None
            for i in range(n):
                el = inputs.nth(i)
                try:
                    accept = el.get_attribute("accept")
                    box = el.bounding_box()
                    vis = el.is_visible()
                    outer = el.evaluate("e => e.outerHTML")[:300]
                    print("  input", i, "accept=", accept, "box=", box, "visible=", vis, "outer=", outer, flush=True)
                    if vis or "zip" in (accept or ""):
                        target = el
                except Exception as e:
                    print("  input", i, "err", e, flush=True)
            if target is None:
                target = inputs.nth(n - 1)
            try:
                print("TEXT1:", page.locator("body").inner_text(timeout=5000)[:500].replace("\n", " | "), flush=True)
            except Exception as e:
                print("TEXT1 err", e, flush=True)
            print("setting files on:", target.evaluate("e => e.outerHTML")[:200], flush=True)
            target.set_input_files(path, timeout=30000)
            for step in range(20):
                page.wait_for_timeout(1500)
                print("t+", round((step + 1) * 1.5, 1), "url:", page.url, flush=True)
                if step in (1, 3, 6, 11):
                    page.screenshot(path=f"vt-{name}-after-{(step + 1)}.png", full_page=True)
                    try:
                        txt = page.locator("body").inner_text(timeout=3000)
                        print("TEXT:", txt[:800].replace("\n", " | "), flush=True)
                    except Exception as e:
                        print("TEXT err", e, flush=True)
                    for fr in page.frames:
                        if fr != page.main_frame:
                            print("  FRAME:", fr.url[:200], flush=True)
                            try:
                                print("    FTEXT:", fr.locator("body").inner_text(timeout=1500)[:250].replace("\n", " | "), flush=True)
                            except Exception:
                                pass
                if "/gui/file/" in page.url or "/gui/analysis/" in page.url:
                    break
            page.wait_for_timeout(6000)
            print("final url:", page.url, "title:", page.title(), flush=True)
            page.screenshot(path=f"vt-{name}-final.png", full_page=True)
            try:
                print("FINAL TEXT:", page.locator("body").inner_text(timeout=5000)[:1200].replace("\n", " | "), flush=True)
            except Exception as e:
                print("FINAL TEXT err", e, flush=True)
            with open(f"vt-{name}-page.html", "w", encoding="utf-8") as f:
                f.write(page.content())
        except Exception as e:
            print("ERROR", name, repr(e), flush=True)
            try:
                page.screenshot(path=f"vt-{name}-error.png", full_page=True)
            except Exception:
                pass
    browser.close()
