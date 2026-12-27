#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy", "pillow"]
# ///
"""Makes the README pictures anew: the banners and the demo in both languages.

Needs Omarchy, sway, grim, ffmpeg, rsvg-convert, the JetBrains Mono Nerd Font,
and a debug build (`cargo build`). The demo runs in a sway that has no screen,
with a home folder of its own: neither your desktop nor your account is touched.
`render.py banner` makes only the banners.
"""
import base64
import io
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

HERE = Path(__file__).resolve().parent
MEDIA = HERE.parent
ROOT = MEDIA.parent
SHELL = Path(os.environ.get("OMARCHY_PATH", "/usr/share/omarchy"))
WIDTH, HEIGHT, FPS = 1200, 660, 10
WORDS = {
    "en": ("Photos and videos to Telegram,", "as posts with previews.",
           "A week in the north", "North diary"),
    "ru": ("Фото и видео в Telegram,", "постами с превью.",
           "Неделя на севере", "Северный дневник"),
}

# name: (sky from the top, sky at the horizon, nearest ridge, light, its place, seed)
SCENES = {
    "fjord": ("#2f6690", "#f3d9b1", "#12263a", "#fff4d6", (.70, .42), 3),
    "dunes": ("#e07a5f", "#f6d6a8", "#5b2333", "#fff1cf", (.28, .36), 11),
    "dawn": ("#5b4b8a", "#f7a072", "#241734", "#ffe3c2", (.52, .50), 23),
    "night": ("#0b132b", "#3a506b", "#05080f", "#f4f1de", (.76, .22), 31),
    "forest": ("#7fb7be", "#e9f5db", "#1b4332", "#ffffff", (.34, .28), 47),
    "lake": ("#4a6fa5", "#dbe9ee", "#16324f", "#ffffff", (.60, .30), 59),
    "autumn": ("#c98b4b", "#fbe8c8", "#5c2a12", "#fff6df", (.40, .32), 71),
}


def rgb(code):
    return np.array([int(code[i:i + 2], 16) for i in (1, 3, 5)], float)


def ridge(rng, width, rough):
    """A line of hills: waves that get shorter and lower."""
    x = np.linspace(0, 1, width)
    waves = (np.sin(2 * np.pi * (2 ** k * x * rng.uniform(.7, 1.3) + rng.random())) * rough ** k
             for k in range(8))
    return sum(waves) / 2


def scene(name, width=1600, height=1200, drift=0.0):
    top, low, near, light, (cx, cy), seed = SCENES[name]
    top, low, near, light = map(rgb, (top, low, near, light))
    rng = np.random.default_rng(seed)
    y = np.linspace(0, 1, height)[:, None]
    x = np.linspace(0, width / height, width)[None, :]
    t = np.clip(y / .68, 0, 1)[..., None] ** 1.2
    im = np.broadcast_to(top * (1 - t) + low * t, (height, width, 3)).copy()
    far = np.hypot(x - cx * width / height, y - cy - drift)[..., None]
    im += (light - im) * (.55 * np.exp(-far * 5) + (far < .055)).clip(0, 1)
    if name == "night":
        for sy, sx, glow in zip(rng.integers(0, height * .55, 260), rng.integers(2, width - 2, 260), rng.random(260)):
            im[sy:sy + 2, sx:sx + 2] += (light - im[sy:sy + 2, sx:sx + 2]) * glow
    rows = np.arange(height)[:, None]
    for n in range(5):
        depth = (n + 1) / 5
        line = (.50 + .10 * n + ridge(rng, width, .52) * (.05 + .035 * n)) * height
        color = low * (1 - depth) ** 1.3 + near * (1 - (1 - depth) ** 1.3)
        inside = np.clip(rows - line[None, :], 0, 1)[..., None]
        mist = np.clip((rows - line[None, :]) / (height * .22), 0, 1)[..., None] * .28 * (1 - depth)
        im += (color + (low - color) * mist - im) * inside
    im += rng.normal(0, 1.6, (height, width, 1))
    return Image.fromarray(im.clip(0, 255).astype("uint8"))


def pictures(folder):
    folder.mkdir()

    def one(name):
        scene(name).save(folder / f"{name}.jpg", quality=93)

    def moving(out, name, count, args):
        frames = folder.parent / out
        frames.mkdir()
        for n in range(count):
            swing = .5 - .5 * np.cos(2 * np.pi * n / count)
            scene(name, 960, 720, .12 * swing).save(frames / f"{n:03}.png")
        subprocess.run(["ffmpeg", "-loglevel", "error", "-framerate", "12", "-i", str(frames / "%03d.png"),
                        *args, str(folder / out)], check=True)

    with ThreadPoolExecutor(4) as pool:
        jobs = [pool.submit(one, name) for name in SCENES]
        jobs.append(pool.submit(moving, "sunset.mp4", "dunes", 60, ["-vf", "loop=2:60", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]))
        jobs.append(pool.submit(moving, "waves.gif", "lake", 18, ["-vf", "scale=480:-1"]))
        for job in jobs:
            job.result()


def banner(lang):
    first, second = WORDS[lang][:2]

    def tile(name, x, y, w, h):
        im = scene(name, w * 3, h * 3)
        data = io.BytesIO()
        im.save(data, "JPEG", quality=90)
        code = base64.b64encode(data.getvalue()).decode()
        return f'<image x="{x}" y="{y}" width="{w}" height="{h}" href="data:image/jpeg;base64,{code}"/>'

    # files on the left, the same files as one post on the right
    loose = "".join(tile(n, x, y, 84, 64) for n, x, y in (
        ("fjord", 610, 64), ("dunes", 610, 136), ("dawn", 610, 208), ("night", 610, 280)))
    post = tile("fjord", 862, 62, 268, 158) + "".join(
        tile(n, 862 + 90 * i, 223, 88, 66) for i, n in enumerate(("dunes", "dawn", "night")))
    svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1200 400" font-family="JetBrainsMono Nerd Font">
<defs><clipPath id="c"><rect x="862" y="62" width="268" height="276" rx="16"/></clipPath></defs>
<rect width="1200" height="400" fill="#FFFCF0"/>
<text x="64" y="178" font-size="82" font-weight="bold" letter-spacing="-3" fill="#100F0F">Relay</text>
<text x="66" y="236" font-size="23" fill="#100F0F">{first}</text>
<text x="66" y="270" font-size="23" fill="#205EA6">{second}</text>
{loose}
<g fill="none" stroke="#B7B5AC" stroke-width="3" stroke-linecap="round" stroke-linejoin="round">
<path d="M712 96 H740 Q754 96 754 110 V290 Q754 304 740 304 H712 M754 200 H836 M824 188 L838 200 L824 212"/></g>
<g clip-path="url(#c)"><rect x="862" y="62" width="268" height="276" fill="#E6E4D9"/>{post}
<rect x="880" y="306" width="150" height="9" rx="4.5" fill="#6F6E69"/><rect x="1078" y="306" width="34" height="9" rx="4.5" fill="#205EA6"/></g>
</svg>'''
    subprocess.run(["rsvg-convert", "-w", "2400", "-o", str(MEDIA / f"banner.{lang}.png")],
                   input=svg.encode(), check=True)


def home(at, lang):
    """A home with nothing of yours: the theme, the language, a pretended login."""
    shutil.copytree(SHELL / "themes/flexoki-light", at / "home/.local/state/omarchy/current/theme")
    (at / "language").write_text(lang)
    state = at / "state/relay"
    state.mkdir(parents=True)
    channel = WORDS[lang][3]
    (state / "account.json").write_text("pretended")
    (state / "channels.json").write_text(f'[{{"id":"-1","title":"{channel}","hash":1}}]')
    (at / "mode").write_text("demo")
    (at / "bin").mkdir()
    (at / "bin/omarchy-notification-send").write_text("#!/bin/sh\n")
    program = at / "bin/relay"
    program.write_text(f'#!/bin/sh\nexec "{ROOT}/target/debug/relay" "$@"\n')
    for f in (at / "bin").iterdir():
        f.chmod(0o755)
    config = at / "config"
    config.mkdir()
    for part in ("Commons", "Ui", "services", "plugins"):
        (config / part).symlink_to(SHELL / "shell" / part)
    (config / "relay").symlink_to(ROOT)
    shutil.copy(HERE / "shell.qml", config)
    (at / "run").mkdir(mode=0o700)
    env = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DISPLAY", "SWAYSOCK")}
    env.update(HOME=str(at / "home"), XDG_CONFIG_HOME=str(at / "home/.config"), XDG_STATE_HOME=str(at / "state"),
               XDG_CACHE_HOME=str(at / "cache"), XDG_RUNTIME_DIR=str(at / "run"),
               OMARCHY_LANGUAGE_FILE=str(at / "language"), RELAY_PRETEND=str(at), RELAY_FREE_MIN="0",
               DEMO_FILES=str(at.parent / "files"), DEMO_CAPTION=WORDS[lang][2], DEMO_PROGRAM=str(program),
               PATH=f"{at / 'bin'}:{os.environ['PATH']}",
               WLR_BACKENDS="headless", WLR_LIBINPUT_NO_DEVICES="1", WLR_RENDERER="pixman")
    subprocess.run([program, "config", "--channel", "-1", "--columns", "5"], env=env, check=True, stdout=subprocess.DEVNULL)
    return env


def demo(lang, at):
    env = home(at, lang)
    log = at / "log"
    (at / "sway").write_text(f"output HEADLESS-1 resolution {WIDTH}x{HEIGHT}\ndefault_border none\n"
                             f'exec "quickshell -p {at}/config > {log} 2>&1; swaymsg exit"\n')
    log.touch()
    sway = subprocess.Popen(["sway", "-c", str(at / "sway")], env=env, start_new_session=True,
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        wait = time.monotonic() + 30
        while "DEMO start" not in log.read_text():
            if sway.poll() is not None or time.monotonic() > wait:
                sys.exit("the window did not open:\n" + log.read_text())
            time.sleep(.05)
        display = next(p.name for p in (at / "run").glob("wayland-*") if not p.name.endswith(".lock"))
        frames, begun = [], time.monotonic()
        (at / "frames").mkdir()
        while sway.poll() is None and time.monotonic() < begun + 60:
            due = begun + len(frames) / FPS
            time.sleep(max(0, due - time.monotonic()))
            shot = at / "frames" / f"{len(frames):04}.ppm"
            if subprocess.run(["grim", "-t", "ppm", str(shot)], env=env | {"WAYLAND_DISPLAY": display},
                              stderr=subprocess.DEVNULL).returncode:
                break
            frames.append((time.monotonic() - begun, shot))
    finally:
        if sway.poll() is None:
            os.killpg(sway.pid, signal.SIGTERM)
        sway.wait()
    said = log.read_text()
    if "DEMO end" not in said:
        sys.exit("the demo broke off:\n" + said)
    # by the clock, in case the recording could not keep up
    listing = at / "listing"
    ends = [t for t, _ in frames[1:]] + [frames[-1][0] + .1]
    listing.write_text("".join(f"file '{f}'\nduration {end - t:.3f}\n" for (t, f), end in zip(frames, ends)))
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0", "-i", str(listing),
                    "-vf", f"fps={FPS},scale=1200:-1", "-c:v", "libwebp_anim", "-loop", "0", "-quality", "80",
                    "-compression_level", "5", str(MEDIA / f"demo.{lang}.webp")], check=True)
    if keep := os.environ.get("STILLS"):  # a folder for a few frames to look at
        for _, f in frames[::max(1, len(frames) // 14)]:
            Image.open(f).save(Path(keep) / f"{lang}-{f.stem}.png")
    print(f"demo.{lang}.webp: {len(frames)} frames in {frames[-1][0]:.1f} s")


def main():
    with ThreadPoolExecutor(2) as pool:
        list(pool.map(banner, WORDS))
        if sys.argv[1:] == ["banner"]:
            return
        with tempfile.TemporaryDirectory() as t:
            pictures(Path(t) / "files")
            for lang in WORDS:
                (Path(t) / lang).mkdir()
            list(pool.map(lambda lang: demo(lang, Path(t) / lang), WORDS))


if __name__ == "__main__":
    main()
