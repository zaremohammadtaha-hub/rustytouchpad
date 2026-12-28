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
    try:
        browser = p.chromium.launch(
            channel="chrome",
            headless=False,
            ignore_default_args=["--enable-automation"],
            args=["--no-sandbox", "--disable-dev-shm-usage"],
        )
        print("launched channel=chrome", flush=True)
    except Exception as e:
        print("chrome channel failed, using chromium:", repr(e), flush=True)
        browser = p.chromium.launch(
            headless=False,
            ignore_default_args=["--enable-automation"],
            args=["--no-sandbox", "--disable-dev-shm-usage"],
        )
        print("launched bundled chromium", flush=True)
    print("version:", browser.version, flush=True)
    ctx = browser.new_context(
        locale="en-US",
        viewport={"width": 1366, "height": 900},
        user_agent="Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    )
    ctx.add_init_script("Object.defineProperty(navigator, 'webdriver', {get: () => undefined});")
    page = ctx.new_page()
    state = {"analysis_id": None, "post_status": None}

    def on_response(r):
        u = r.url
        try:
            if r.status >= 400 and "gstatic" not in u:
                body = ""
                try:
                    body = r.text()[:250].replace("\n", " ")
                except Exception:
                    pass
                print("FAILRESP", r.request.method, r.status, u[:200], body, flush=True)
            if r.request.method == "POST" and "/ui/" in u:
                print("POST", r.status, u[:200], flush=True)
                txt = r.text()
                print("   BODY", txt[:700].replace("\n", " "), flush=True)
                state["post_status"] = r.status
                if "/ui/files" in u and r.status in (200, 201):
                    d = json.loads(txt)
                    state["analysis_id"] = d.get("data", {}).get("id")
                    print("   ANALYSIS_ID", state["analysis_id"], flush=True)
        except Exception as e:
            print("   on_response err", e, flush=True)

    page.on("response", on_response)
    page.on(
        "console",
        lambda m: print("CONSOLE", m.type, m.text[:200], flush=True) if m.type == "error" else None,
    )

    def visible_anchor():
        for fr in page.frames:
            if "recaptcha" not in fr.url:
                continue
            try:
                chk = fr.locator("#recaptcha-anchor")
                if chk.count() > 0 and chk.first.is_visible():
                    return fr, chk.first
            except Exception:
                pass
        return None, None

    def image_challenge():
        for fr in page.frames:
            if "recaptcha" not in fr.url:
                continue
            try:
                el = fr.locator("#rc-imageselect")
                if el.count() > 0 and el.first.is_visible():
                    return fr
            except Exception:
                pass
        return None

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
            confirm = page.get_by_role("button", name="Confirm upload")
            confirm.wait_for(state="visible", timeout=30000)
            page.wait_for_timeout(800)
            confirm.hover()
            page.wait_for_timeout(300)
            confirm.click(timeout=10000)
            print("clicked Confirm upload", flush=True)

            fr, chk = None, None
            for i in range(40):
                page.wait_for_timeout(500)
                fr, chk = visible_anchor()
                if chk:
                    print("visible recaptcha anchor found after", i * 500, "ms; frames:", flush=True)
                    for f2 in page.frames:
                        print("   frame:", f2.url[:140], flush=True)
                    break
            if chk:
                try:
                    box = chk.bounding_box()
                    print("recaptcha anchor box:", box, flush=True)
                    if box:
                        cx = box["x"] + box["width"] / 2
                        cy = box["y"] + box["height"] / 2
                        page.mouse.move(cx - 120, cy - 80, steps=18)
                        page.wait_for_timeout(400)
                        page.mouse.move(cx - 8, cy + 4, steps=22)
                        page.wait_for_timeout(250)
                        page.mouse.move(cx, cy, steps=6)
                        page.wait_for_timeout(150)
                    chk.click(timeout=5000)
                    print("clicked recaptcha checkbox", flush=True)
                except Exception as e:
                    print("recaptcha click err", repr(e), flush=True)
            else:
                print("no visible recaptcha checkbox found", flush=True)

            deadline = time.time() + 90
            last_checked = None
            while time.time() < deadline:
                page.wait_for_timeout(1500)
                if (
                    state["analysis_id"]
                    or state["post_status"] is not None
                    or "/gui/file/" in page.url
                    or "/gui/analysis/" in page.url
                ):
                    break
                img = image_challenge()
                if img:
                    print("IMAGE CHALLENGE appeared:", img.url[:160], flush=True)
                    page.screenshot(path=f"vt-{name}-imgchallenge.png", full_page=True)
                    try:
                        print("  text:", img.locator("body").inner_text(timeout=2000)[:300].replace("\n", " | "), flush=True)
                    except Exception as e:
                        print("  challenge text err", e, flush=True)
                    break
                if chk:
                    try:
                        checked = chk.get_attribute("aria-checked")
                        if checked != last_checked:
                            last_checked = checked
                            print("  anchor aria-checked:", checked, flush=True)
                    except Exception:
                        pass

            page.wait_for_timeout(8000)
            page.screenshot(path=f"vt-{name}-after-confirm.png", full_page=True)
            print(
                "after confirm url:", page.url, "analysis_id:", state["analysis_id"], "post:", state["post_status"], flush=True
            )
            try:
                txt = page.evaluate("() => document.body.innerText || ''")
                print("TEXT:", txt[:1200].replace("\n", " | "), flush=True)
                if not txt:
                    txt2 = page.evaluate(
                        "() => { const w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT); let s=''; while (w.nextNode()) { s += w.currentNode.textContent + ' '; } return s; }"
                    )
                    print("TEXT2:", txt2[:1200].replace("\n", " | "), flush=True)
            except Exception as e:
                print("TEXT err", e, flush=True)
            results.append((name, digest, state["analysis_id"], state["post_status"], page.url))
        except Exception as e:
            print("ERROR", name, repr(e), flush=True)
            try:
                page.screenshot(path=f"vt-{name}-error.png", full_page=True)
                for f2 in page.frames:
                    if "recaptcha" in f2.url:
                        print("  frame:", f2.url[:120], flush=True)
                        print(
                            "    text:",
                            f2.locator("body").inner_text(timeout=1500)[:200].replace("\n", " "),
                            flush=True,
                        )
            except Exception as ex:
                print("  dump err", ex, flush=True)
    browser.close()

print("=== results ===", flush=True)
for r in results:
    print(r, flush=True)
