"""Maintainer-only browser upload. Never persist an Actions session."""
import os
import re
from contextlib import contextmanager
from pathlib import Path
from urllib.parse import urlsplit

ORIGIN = 'https://pc.woozooo.com/'
HOME = ORIGIN + 'mydisk.php'
SHARE = re.compile(r'https://savemyliver\.lanzoul\.com/[A-Za-z0-9_-]+/?')


def take_cookies():
    pairs = [(key, os.environ.pop('SML_LANZOU_' + key.upper(), '')) for key in ('ylogin', 'phpdisk_info')]
    if any(not value or re.search(r'[\s;]', value) for _, value in pairs):
        raise ValueError('Missing or invalid project session')
    return [dict(name=name, value=value, url=ORIGIN, secure=True, httpOnly=True) for name, value in pairs]


def allow_request(route):
    url = urlsplit(route.request.url)
    if url.scheme == 'https' and url.netloc.endswith(('.woozooo.com', '.lanzou.com')):
        route.continue_()
    else:
        route.abort()


@contextmanager
def session(*, interactive=False):
    from playwright.sync_api import sync_playwright

    hosted = os.getenv('GITHUB_ACTIONS') == 'true'
    cookies = take_cookies() if hosted else None
    with sync_playwright() as p:
        if hosted:
            browser = p.chromium.launch(channel='chrome', headless=True)
            context = browser.new_context(accept_downloads=False, service_workers='block')
            context.add_cookies(cookies)
            context.route('**/*', allow_request)
        else:
            profile = Path(os.environ['SML_LANZOU_PROFILE'])
            if (not profile.is_absolute() or profile.name != 'sml-lanzou-profile'
                    or profile.resolve().is_relative_to(Path.cwd().resolve()) or profile.is_symlink()):
                raise ValueError('Use a dedicated absolute sml-lanzou-profile directory outside the checkout')
            if not interactive and not (profile / 'Default').is_dir():
                raise ValueError('Run login on the dedicated publisher machine first')
            profile.mkdir(mode=0o700, parents=True, exist_ok=True)
            context = p.chromium.launch_persistent_context(str(profile), headless=not interactive,
                                                           accept_downloads=False)
        try:
            page = context.pages[0] if not hosted and context.pages else context.new_page()
            page.goto(HOME, wait_until='domcontentloaded', timeout=45000)
            yield page
        finally:
            context.close()
            if hosted:
                browser.close()


def manager(page):
    if not page.url.startswith(ORIGIN):
        raise ValueError('Login required; refresh the project session manually')
    # Wait for the control inside the actual iframe, not a transient window.name.
    page.frame_locator('#mainframe').locator('.diskdao3').filter(has_text='上传文件').wait_for(timeout=30000)
    element = page.locator('#mainframe').element_handle(timeout=5000)
    frame = element.content_frame() if element else None
    if not frame:
        raise ValueError('File manager iframe detached')
    if not frame.url.startswith(ORIGIN) or not page.url.startswith(ORIGIN):
        raise ValueError('Unexpected file manager origin')
    return frame


def login():
    if os.environ.get('CI') or os.environ.get('GITHUB_ACTIONS') or not os.isatty(0):
        raise ValueError('Interactive login is local only')
    with session(interactive=True) as page:
        input('Complete login in the project browser, return to the file manager, then press Enter: ')
        manager(page)
        print('File manager available. No credentials exported.')


def share_url(text):
    if re.search(r'提取码|密码|pass(?:word|code)', text, re.I):
        raise ValueError('Share requires an access code; no public source registered')
    value = re.sub(r'^(?:分享链接|链接|地址)[：:]\s*', '', text.strip())
    if not SHARE.fullmatch(value):
        raise ValueError('Unexpected share format or domain; no public source registered')
    return value


def listing(frame, name):
    # Refuse an empty or still-loading root instead of assuming no duplicates.
    frame.locator('.f_name_title').first.wait_for(state='attached', timeout=20000)
    more = frame.locator('#filemore')
    if more.is_visible():
        more.locator('span.btn').filter(has_text='显示更多文件').click(timeout=10000)
        more.wait_for(state='hidden', timeout=15000)
    return frame.locator('.f_name_title').filter(has_text=re.compile(r'^\s*' + re.escape(name) + r'\s*$', re.I))


def upload(frame, path):
    from playwright.sync_api import TimeoutError as BrowserTimeout

    items = listing(frame, path.name)
    if not items.count():
        page = frame.page
        frame.locator('.diskdao3').filter(has_text='上传文件').click()
        frame.locator('#filePicker input[type=file]').set_input_files(str(path.resolve()))
        frame.get_by_text('开始上传', exact=True).click()
        # Never navigate the uploading page away while a transfer may still be active.
        print('Lanzou: upload submitted; checking remote listing', flush=True)
        probe = None
        for _ in range(12):
            try:
                items.first.wait_for(state='attached', timeout=40000)
            except BrowserTimeout:
                if probe is None:
                    probe = page.context.new_page()
                frame_page = probe
            else:
                frame_page = page
            frame_page.goto(HOME, wait_until='domcontentloaded', timeout=45000)
            frame = manager(frame_page)
            refreshed = listing(frame, path.name)
            if refreshed.count() or frame_page is page:
                items = refreshed
                break
        else:
            raise ValueError('No confirmed upload after polling; inspect before retrying')
    if items.count() != 1:
        raise ValueError('Upload missing or ambiguous after refresh; inspect before retrying')
    print('Lanzou: unique remote listing confirmed; checking share', flush=True)
    items.first.click()
    box = frame.locator('#f_sha1')
    box.wait_for(state='visible')
    frame.wait_for_function("() => document.querySelector('#f_sha1')?.innerText.includes('https://')")
    return {'page': share_url(box.inner_text()), 'requires_manual_readback': True}


def publish(path, asset):
    if path.name != asset['filename']:
        raise ValueError('Unexpected release name')
    with session() as page:
        return upload(manager(page), path)
