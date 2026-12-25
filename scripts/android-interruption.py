"""Drive Funkot Player through phone calls on a disposable Android emulator.

Installs the APK, plays generated tones, places real calls through the emulator's
modem, presses the app's button and the shade's media controls, and records whether
the music comes back and whether the next call pauses it. Python 3.12+, standard library, adb.

Exit status: 0 every scenario passed, 1 a scenario failed, 2 blocked before or
outside a scenario, or the cleanup failed. Results are in OUTPUT/result.json.
"""
import argparse
import datetime
import hashlib
import json
import math
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile
import time
import wave
import xml.etree.ElementTree as ET

APP = "jp.hatsuboshi.funkotplayer"
ACTIVITY = f"{APP}/.MainActivity"
MUSIC = f"/sdcard/Android/data/{APP}/files/Music"
CALLER = "5550100"
SETTLE = 4  # seconds a wrong resume gets to show up after the call

# name: (presses before the call, presses during it, state after it). The
# expectations come from the entries on pausing in CONTEXT.md and the decision on
# #271. Music that plays after the call must also pause for the next one (#273).
SCENARIOS = {
    "no-press": ((), (), "PLAYING"),
    "app-play-then-pause": ((), ("app:Resume", "app:Pause"), "PAUSED"),
    "app-play": ((), ("app:Resume",), "PLAYING"),
    "app-play-pause-play": ((), ("app:Resume", "app:Pause", "app:Resume"), "PLAYING"),
    "app-paused-before-play": (("app:Pause",), ("app:Resume",), "PLAYING"),
    "shade-play-then-pause": ((), ("shade:Play", "shade:Pause"), "PAUSED"),
    "shade-play": ((), ("shade:Play",), "PLAYING"),
    "shade-play-pause-play": ((), ("shade:Play", "shade:Pause", "shade:Play"), "PLAYING"),
}


class Blocked(RuntimeError):
    """The recipe could not reach the behaviour it checks."""


class Failed(RuntimeError):
    """The app was exercised and did something else."""


class Device:
    def __init__(self, adb, serial, log):
        self.adb, self.serial, self.log = adb, serial, log

    def run(self, *args, check=True, timeout=120):
        done = subprocess.run([self.adb, "-s", self.serial, *args], capture_output=True, text=True,
                              encoding="utf-8", errors="replace", timeout=timeout)
        self.log.write(f"{time.strftime('%H:%M:%S')} {' '.join(args)[:200]} -> {done.returncode}\n")
        self.log.flush()
        if check and done.returncode:
            raise Blocked(f"adb {' '.join(args)[:80]}: {(done.stderr or done.stdout).strip()[-300:]}")
        return done.stdout

    def shell(self, command, **options):
        return self.run("shell", command, **options)

    def wait(self, what, probe, seconds, error=Blocked):
        deadline = time.monotonic() + seconds
        while True:
            value = probe()
            if value:
                return value
            if time.monotonic() > deadline:
                raise error(f"timed out after {seconds}s waiting for {what}")
            time.sleep(0.3)

    def playback(self):
        """The state the app's MediaSession publishes; see README, Working with a device."""
        dump = self.shell("dumpsys media_session")
        block = dump[dump.find(f"package={APP}"):] if f"package={APP}" in dump else ""
        match = re.search(r"state=PlaybackState \{state=(\w+)", block)
        return match[1] if match else None

    def nodes(self):
        self.shell("uiautomator dump /sdcard/funkot-ui.xml", check=False)
        text = self.shell("cat /sdcard/funkot-ui.xml", check=False)
        try:
            return list(ET.fromstring(text[text.index("<?xml"):]).iter("node"))
        except (ValueError, ET.ParseError):
            return []

    def find(self, label, package, seconds=30):
        def find():
            for node in self.nodes():
                if node.get("package") != package or node.get("enabled") != "true":
                    continue
                if label in (node.get("text"), node.get("content-desc")):
                    x1, y1, x2, y2 = map(int, re.findall(r"\d+", node.get("bounds")))
                    if x2 > x1 and y2 > y1:
                        return (x1 + x2) // 2, (y1 + y2) // 2
            return None
        return self.wait(f"the '{label}' control of {package}", find, seconds)

    def tap(self, position):
        self.shell("input tap {} {}".format(*position))


def tone(path, frequency, seconds=240, rate=22050):
    """A 180 BPM beep. Each file differs, so the library keeps both."""
    beat = rate * 60 // 180
    one = b"".join(
        struct.pack("<h", int(9000 * math.exp(-8 * i / beat) * math.sin(2 * math.pi * frequency * i / rate)))
        for i in range(beat)
    )
    with wave.open(str(path), "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(rate)
        out.writeframes(one * (seconds * rate // beat))


def screenshot(device, path):
    device.shell("screencap -p /sdcard/funkot.png", check=False)
    device.run("pull", "/sdcard/funkot.png", str(path), check=False)


def launch(device):
    device.shell("cmd statusbar collapse")
    device.shell(f"am start -W -n {ACTIVITY}")


def shade_button(device):
    """Where the shade's play/pause button is. uiautomator cannot read the shade
    during a call, because the call timer never lets the screen go idle; the
    media controls sit above the call, so they do not move."""
    device.shell("cmd statusbar expand-notifications")
    position = device.find("Pause", "com.android.systemui")
    device.shell("cmd statusbar collapse")
    return position


def press(device, action, shade):
    surface, control = action.split(":")
    if surface == "app":
        launch(device)
        device.tap(device.find(control, APP))
    else:
        device.shell("cmd statusbar expand-notifications")
        time.sleep(1.5)  # the shade's opening animation
        device.tap(shade)
    want = "PAUSED" if control == "Pause" else "PLAYING"
    device.wait(f"{want} after {action}", lambda: device.playback() == want, 10)


def call_holds_focus(device):
    return "client: AudioFocus_For_Phone" in device.shell("dumpsys audio")


def phone_call(device, during, shade, out, evidence):
    """Take one call from ringing to over. Music that plays when it comes must pause."""
    playing = device.playback() == "PLAYING"
    device.run("emu", "gsm", "call", CALLER)
    try:
        # A press before this would still get the focus, as if there were no call.
        device.wait("the call to take the audio focus", lambda: call_holds_focus(device), 15)
        if playing:
            device.wait(f"the {evidence} to pause the music", lambda: device.playback() == "PAUSED", 15, Failed)
        device.run("emu", "gsm", "accept", CALLER)
        device.wait("the call to be active", lambda: "mCallState=2" in device.shell("dumpsys telephony.registry"), 10)
        for action in during:
            press(device, action, shade)
        (out / f"focus-during-{evidence}.txt").write_text(
            device.shell("dumpsys audio | grep -A12 'Audio Focus stack'"))
    except (Failed, Blocked):
        screenshot(device, out / f"during-{evidence}.png")
        raise
    finally:
        device.run("emu", "gsm", "cancel", CALLER, check=False)
        device.shell("cmd statusbar collapse", check=False)
        device.wait("the call to be over", lambda: not call_holds_focus(device), 15)


def settle(device, expected, when):
    if expected == "PLAYING":
        device.wait(f"music after {when}", lambda: device.playback() == expected, 10, Failed)
    deadline = time.monotonic() + SETTLE
    while time.monotonic() < deadline:
        state = device.playback()
        if state != expected:
            raise Failed(f"{state} after {when}, expected {expected}")
        time.sleep(0.3)


def scenario(device, before, during, expected, out):
    if device.playback() != "PLAYING":
        device.shell("cmd media_session dispatch play")
        device.wait("music before the call", lambda: device.playback() == "PLAYING", 10)
    shade = shade_button(device) if any(action.startswith("shade") for action in during) else None
    for action in before:
        press(device, action, shade)
    phone_call(device, during, shade, out, "call")
    settle(device, expected, "the call")
    if expected == "PLAYING":
        phone_call(device, (), shade, out, "next-call")
        settle(device, "PLAYING", "the next call")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--serial", required=True, help="a disposable emulator, such as emulator-5580")
    parser.add_argument("--apk", type=Path, required=True, help="debug APK with the emulator's ABI")
    parser.add_argument("--revision", required=True, help="commit the APK was built from")
    parser.add_argument("--output", type=Path, required=True, help="new or empty evidence directory")
    parser.add_argument("--adb", default="adb")
    parser.add_argument("--only", choices=SCENARIOS, action="append", help="run only this scenario (repeatable)")
    args = parser.parse_args()
    if not re.fullmatch(r"emulator-\d+", args.serial):
        parser.error("--serial must be an emulator; a phone holds the owner's app, library and calls")
    args.output.mkdir(parents=True, exist_ok=True)
    if any(args.output.iterdir()):
        parser.error("evidence directory is not empty")

    result = {
        "started": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "feature": "interruption", "revision": args.revision, "status": "blocked",
        "apk_sha256": hashlib.sha256(args.apk.read_bytes()).hexdigest(),
        "scenarios": {name: {"expected": expected, "status": "not-run"} for name, (_, _, expected) in SCENARIOS.items()},
        "cleanup": "not-run",
    }
    installed = False
    with (args.output / "adb.log").open("w", encoding="utf-8") as log:
        device = Device(args.adb, args.serial, log)
        try:
            result["device"] = {
                key: device.shell(f"getprop {prop}").strip()
                for key, prop in (("android", "ro.build.version.release"), ("abi", "ro.product.cpu.abi"),
                                  ("image", "ro.build.fingerprint"), ("locale", "ro.product.locale"))
            }
            if device.shell("getprop sys.boot_completed").strip() != "1":
                raise Blocked("the emulator has not finished booting")
            if "NavigationBar0" in device.shell("dumpsys window windows"):
                raise Blocked("start the emulator with -prop qemu.hw.mainkeys=1; its navigation bar covers the app's button")
            if result["device"]["locale"] != "en-US":
                raise Blocked("the control names below are the en-US ones")
            if APP in device.shell("pm list packages"):
                raise Blocked(f"{APP} is already installed; this run owns only what it installs")
            # The call's heads-up notification takes the first tap anywhere on the screen.
            device.shell("settings put global heads_up_notifications_enabled 0")
            device.run("install", "-g", str(args.apk), timeout=300)
            installed = True
            launch(device)
            device.wait("the app's Music folder", lambda: "Music" in device.shell(f"ls -d {MUSIC}", check=False), 40)
            with tempfile.TemporaryDirectory() as scratch:
                for index, frequency in enumerate((220, 330)):
                    path = Path(scratch) / f"tone{index}.wav"
                    tone(path, frequency)
                    device.run("push", str(path), MUSIC)
            device.shell(f"am force-stop {APP}")
            launch(device)
            device.tap(device.find("Start", APP, 60))
            device.wait("music after Start", lambda: device.playback() == "PLAYING", 60)
            for name, (before, during, expected) in SCENARIOS.items():
                if args.only and name not in args.only:
                    continue
                entry = result["scenarios"][name]
                evidence = args.output / name
                evidence.mkdir()
                launch(device)
                try:
                    scenario(device, before, during, expected, evidence)
                    entry["status"] = "pass"
                except (Failed, Blocked) as error:
                    entry.update(status="fail" if isinstance(error, Failed) else "blocked", error=str(error))
                    screenshot(device, evidence / "after.png")
                (evidence / "media_session.txt").write_text(device.shell("dumpsys media_session"), encoding="utf-8")
                print(f"{name}: {entry['status']} {entry.get('error', '')}".rstrip(), flush=True)
            states = {entry["status"] for entry in result["scenarios"].values()} - {"not-run"}
            result["status"] = "fail" if "fail" in states else "blocked" if "blocked" in states else "pass"
        except (Blocked, OSError, subprocess.SubprocessError) as error:
            result["error"] = str(error)
            print(f"blocked: {error}", file=sys.stderr)
        finally:
            try:
                if installed:
                    (args.output / "logcat.txt").write_text(
                        device.run("logcat", "-d", "-s", "funkot:*", "AndroidRuntime:E", check=False), encoding="utf-8")
                    device.run("uninstall", APP)
                device.shell("rm -f /sdcard/funkot-ui.xml /sdcard/funkot.png")
                gone = APP not in device.shell("pm list packages")
                result["cleanup"] = "pass" if gone else "fail"
            except (Blocked, OSError, subprocess.SubprocessError) as error:
                result["cleanup"] = f"fail: {error}"
            (args.output / "result.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(f"{result['status']}, cleanup {result['cleanup']}: {args.output / 'result.json'}")
    if result["cleanup"] != "pass" or result["status"] == "blocked":
        return 2
    return 0 if result["status"] == "pass" else 1


if __name__ == "__main__":
    sys.exit(main())
