import glob
import hashlib
import json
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

results = []

with sync_playwright() as p:
    browser = p.chromium.launch(headless=False, args=["--no-sandbox", "--disable-dev-shm-usage"])
    ctx = browser.new_context(
        locale="en-US",
        viewport={"width": 1366, "height": 900},
        user_agent="Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    )
    page = ctx.new_page()
    state = {"analysis_id": None, "post_status": None}

    def on_response(r):
        u = r.url
        if "/ui/files" in u or "/ui/analyses" in u:
            if r.request.method == "POST":
                print("RESP", r.request.method, r.status, u[:220], flush=True)
                try:
                    txt = r.text()
                    print("   BODY", txt[:700].replace("\n", " "), flush=True)
                    state["post_status"] = r.status
                    if "/ui/files" in u and r.status in (200, 201):
                        d = json.loads(txt)
                        state["analysis_id"] = d.get("data", {}).get("id")
                        print("   ANALYSIS_ID", state["analysis_id"], flush=True)
                except Exception as e:
                    print("   BODY err", e, flush=True)

    page.on("response", on_response)
    page.on(
        "console",
        lambda m: print("CONSOLE", m.type, m.text[:200], flush=True) if m.type == "error" else None,
    )

    for path in files:
        name = os.path.basename(path)
        digest = sha(path)
        state["analysis_id"] = None
        state["post_status"] = None
        print("=== uploading", name, digest, flush=True)
        try:
            page.goto("https://www.virustotal.com/gui/home/upload", wait_until="domcontentloaded", timeout=120000)
            page.wait_for_timeout(6000)
            print("open url:", page.url, "title:", page.title(), flush=True)
            inputs = page.locator("input[type=file]")
            print("file inputs:", inputs.count(), flush=True)
            target = page.locator("input[type=file]#fileSelector").last
            target.set_input_files(path, timeout=30000)
            print("selected; waiting for the confirm button", flush=True)
            confirm = page.get_by_role("button", name="Confirm upload")
            confirm.wait_for(state="visible", timeout=30000)
            page.screenshot(path=f"vt-{name}-ready.png", full_page=True)
            confirm.click(timeout=10000)
            print("clicked Confirm upload", flush=True)
            deadline = time.time() + 150
            while time.time() < deadline:
                page.wait_for_timeout(1500)
                if (
                    state["analysis_id"]
                    or state["post_status"] is not None
                    or "/gui/file/" in page.url
                    or "/gui/analysis/" in page.url
                ):
                    break
            page.wait_for_timeout(8000)
            page.screenshot(path=f"vt-{name}-after-confirm.png", full_page=True)
            print(
                "after confirm url:", page.url, "analysis_id:", state["analysis_id"], "post:", state["post_status"], flush=True
            )
            try:
                txt = page.evaluate("() => document.body.innerText || ''")
                print("TEXT:", txt[:1200].replace("\n", " | "), flush=True)
            except Exception as e:
                print("TEXT err", e, flush=True)
            results.append((name, digest, state["analysis_id"], state["post_status"], page.url))
        except Exception as e:
            print("ERROR", name, repr(e), flush=True)
            try:
                page.screenshot(path=f"vt-{name}-error.png", full_page=True)
                for fr in page.frames:
                    if "recaptcha" in fr.url:
                        print(
                            "  recaptcha frame:",
                            fr.locator("body").inner_text(timeout=1500)[:200].replace("\n", " "),
                            flush=True,
                        )
                txt = page.evaluate("() => document.body.innerText || ''")
                print("ERR TEXT:", txt[:800].replace("\n", " | "), flush=True)
            except Exception as ex:
                print("  dump err", ex, flush=True)
    browser.close()

print("=== results ===", flush=True)
for r in results:
    print(r, flush=True)
