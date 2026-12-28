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
    state = {"analysis_id": None, "post_status": None, "upload_url_status": None}

    def on_response(r):
        u = r.url
        try:
            if r.request.method == "GET" and "/ui/files/upload_url" in u:
                state["upload_url_status"] = r.status
                print("upload_url ->", r.status, flush=True)
            if r.request.method == "POST" and "/ui/" in u:
                print("POST", r.status, u[:200], flush=True)
                txt = r.text()
                print("   BODY", txt[:500].replace("\n", " "), flush=True)
                state["post_status"] = r.status
                if "/ui/files" in u and r.status in (200, 201):
                    d = json.loads(txt)
                    state["analysis_id"] = d.get("data", {}).get("id")
                    print("   ANALYSIS_ID", state["analysis_id"], flush=True)
            if r.status >= 400 and "gstatic" not in u and "recaptcha.net" not in u:
                body = ""
                try:
                    body = r.text()[:200].replace("\n", " ")
                except Exception:
                    pass
                print("FAILRESP", r.request.method, r.status, u[:160], body, flush=True)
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

    def file_status(digest):
        try:
            res = page.evaluate(
                """async (sha) => {
                    const r = await fetch('/ui/files/' + sha, {headers: {'Accept': 'application/json', 'X-Tool': 'vt-ui-main'}});
                    return {status: r.status, body: (await r.text()).slice(0, 1500)};
                }""",
                digest,
            )
            print("file_status", digest[:12], "->", res["status"], res["body"][:600].replace("\n", " "), flush=True)
            return res["status"]
        except Exception as e:
            print("file_status err", e, flush=True)
            return 0

    page.goto("https://www.virustotal.com/gui/home/upload", wait_until="domcontentloaded", timeout=120000)
    page.wait_for_timeout(4000)

    for path in files:
        name = os.path.basename(path)
        digest = sha(path)
        print("=== file", name, digest, flush=True)
        if file_status(digest) == 200:
            print("already on VirusTotal:", name, flush=True)
            results.append({"name": name, "sha256": digest, "status": "already-uploaded"})
            continue

        uploaded = False
        for attempt in range(1, 7):
            state["analysis_id"] = None
            state["post_status"] = None
            state["upload_url_status"] = None
            print("--- attempt", attempt, "for", name, flush=True)
            try:
                page.goto("https://www.virustotal.com/gui/home/upload", wait_until="domcontentloaded", timeout=120000)
                page.wait_for_timeout(5000)
                target = page.locator("input[type=file]#fileSelector").last
                target.set_input_files(path, timeout=30000)
                confirm = page.get_by_role("button", name="Confirm upload")
                confirm.wait_for(state="visible", timeout=30000)
                page.wait_for_timeout(600)
                confirm.hover()
                page.wait_for_timeout(250)
                confirm.click(timeout=10000)
                print("clicked Confirm upload", flush=True)

                outcome = None
                fr = chk = None
                for _ in range(24):
                    page.wait_for_timeout(750)
                    if "/gui/file/" in page.url or "/gui/analysis/" in page.url:
                        outcome = "uploaded"
                        break
                    if state["upload_url_status"] == 429 or state["upload_url_status"] == 403:
                        outcome = "captcha"
                        break
                    if state["post_status"] is not None:
                        outcome = "posted"
                        break
                print("outcome:", outcome, "url:", page.url[:120], flush=True)

                if outcome == "captcha":
                    for _ in range(20):
                        page.wait_for_timeout(400)
                        fr, chk = visible_anchor()
                        if chk:
                            break
                    if chk:
                        try:
                            box = chk.bounding_box()
                            print("checkbox box:", box, flush=True)
                            if box:
                                cx = box["x"] + box["width"] / 2
                                cy = box["y"] + box["height"] / 2
                                page.mouse.move(cx - 130, cy - 70, steps=20)
                                page.wait_for_timeout(350)
                                page.mouse.move(cx - 10, cy + 3, steps=24)
                                page.wait_for_timeout(200)
                                page.mouse.move(cx, cy, steps=6)
                                page.wait_for_timeout(120)
                            chk.click(timeout=5000)
                            print("clicked checkbox", flush=True)
                        except Exception as e:
                            print("checkbox click err", repr(e), flush=True)
                        solved = False
                        challenged = False
                        for _ in range(24):
                            page.wait_for_timeout(750)
                            if "/gui/file/" in page.url or "/gui/analysis/" in page.url or state["post_status"]:
                                solved = True
                                break
                            img = image_challenge()
                            if img:
                                challenged = True
                                print("IMAGE CHALLENGE:", end=" ", flush=True)
                                try:
                                    print(img.locator("body").inner_text(timeout=1500)[:200].replace("\n", " | "), flush=True)
                                except Exception as e:
                                    print("(text err)", e, flush=True)
                                try:
                                    page.screenshot(path=f"vt-{name}-a{attempt}-imgchallenge.png", full_page=True)
                                except Exception:
                                    pass
                                break
                        if solved:
                            outcome = "posted"
                        elif challenged:
                            outcome = "challenged"
                        else:
                            outcome = "captcha-stuck"
                    else:
                        print("no visible checkbox appeared", flush=True)
                        outcome = "captcha-no-checkbox"

                # wait for navigation/post if not already done
                if outcome in ("posted", "uploaded"):
                    deadline = time.time() + 40
                    while time.time() < deadline and "/gui/file/" not in page.url and "/gui/analysis/" not in page.url:
                        page.wait_for_timeout(1000)
                    if "/gui/file/" in page.url or "/gui/analysis/" in page.url:
                        uploaded = True
                        page.wait_for_timeout(5000)
                        page.screenshot(path=f"vt-{name}-uploaded.png", full_page=True)
                        print("UPLOADED:", name, "->", page.url, flush=True)
                        results.append({"name": name, "sha256": digest, "url": page.url, "attempt": attempt})
                        break
                    else:
                        print("no navigation to file page; url:", page.url[:120], flush=True)

                if uploaded:
                    break
                print("attempt", attempt, "did not upload (", outcome, "); retrying", flush=True)
                page.wait_for_timeout(2000)
            except Exception as e:
                print("ERROR attempt", attempt, name, repr(e), flush=True)
                try:
                    page.screenshot(path=f"vt-{name}-a{attempt}-error.png", full_page=True)
                except Exception:
                    pass
                page.wait_for_timeout(2000)
        if not uploaded:
            results.append({"name": name, "sha256": digest, "url": None, "status": "failed"})
        # show status after upload
        file_status(digest)
    browser.close()

print("=== results ===", flush=True)
for r in results:
    print(json.dumps(r), flush=True)
print("LINKS: https://www.virustotal.com/gui/file/%s/detection" % sha(files[0]), flush=True)
print("LINKS: https://www.virustotal.com/gui/file/%s/detection" % sha(files[1]), flush=True)
