"""kodeOS - kodediy/KodeOS, the newest, with the kode-sdk it pins - in the simulator."""

import asyncio
import json
import re
import os
import shutil
import subprocess
import time
import zlib
from pathlib import Path

import pytest

import kd
from emu_helpers import boot, clock_runs, console_line, console_ready, firmware, frame_where, install, no_panic
from screen import Screen
from test_io_emu import click, part_shows
from test_panel_emu import collect

pytestmark = pytest.mark.emu

RADIO = Path(__file__).parent / "fixtures" / "radio"
# kodeOS booting, in whichever line names it first: ESP-IDF's app_init (at an
# info level KodeOS keeps quiet), kode-sdk's boot line, or esp-emu's loader.
KODEOS_BOOTS = r"Project name:\s+kodeos|\bkode kodeos \S+ \(|\bApp kodeos \S+ from flash offset"


@pytest.fixture(scope="module")
def kodeos(exe):
    """The newest kodeOS: kodediy/KodeOS at its default branch, with the
    kode-sdk it pins, brought up to date at every session (offline, it stays
    as it was). $KODEOS points at a checkout to test as it is."""
    from conftest import CACHE
    if os.environ.get("KODEOS"):
        return firmware(exe, Path(os.environ["KODEOS"]))
    src = CACHE / "KodeOS"
    git = ["git", "-c", "url.https://github.com/.insteadOf=git@github.com:"]
    if not src.exists():
        subprocess.run(git + ["clone", "-q", "--depth", "1", "--recurse-submodules", "--shallow-submodules",
                              "https://github.com/kodediy/KodeOS.git", str(src)], check=True)
    else:
        fetched = subprocess.run(git + ["-C", str(src), "fetch", "-q", "--depth", "1", "origin", "HEAD"],
                                 capture_output=True, text=True)
        if fetched.returncode == 0:
            subprocess.run(["git", "-C", str(src), "reset", "-q", "--hard", "FETCH_HEAD"], check=True)
            subprocess.run(git + ["-C", str(src), "submodule", "update", "-q", "--init", "--depth", "1"], check=True)
        else:
            print(f"KodeOS: could not fetch, testing {src} as it is: {fetched.stderr.strip()}")
    return firmware(exe, src)


@pytest.fixture(scope="module")
def display_lvgl(exe, kode_sdk):
    return firmware(exe, kode_sdk / "examples" / "display_lvgl", sdk=kode_sdk)


@pytest.fixture(scope="module")
def radio(exe, kode_sdk):
    return firmware(exe, RADIO, sdk=kode_sdk)


def heard_from(k):
    """The console lines from now on, and a wait for one: the lines up to the
    one matched are used up, so the next wait is for a later line."""
    heard: list[str] = []
    k.on_line.append(heard.append)

    async def until(pattern, timeout=60):
        loop = asyncio.get_running_loop()
        end = loop.time() + timeout
        while loop.time() < end:
            for i, l in enumerate(heard):
                if re.search(pattern, l):
                    del heard[:i + 1]
                    return l
            await asyncio.sleep(0.05)
        raise TimeoutError(f"no {pattern!r}; last:\n" + "\n".join(k.console[-30:]))
    return heard, until


async def put_file(k, until, path, data):
    """What kcli's file-put does: `file_put`, then the raw bytes a chunk per
    >|ack over the serial port, and kodeOS checks the CRC."""
    await k.console_in(f'file_put path="{path}" size={len(data)} crc32={zlib.crc32(data)}')
    ready = await until(r"^>\|ready chunk=\d+|^>err")
    assert ready.startswith(">|ready"), ready
    step = int(re.search(r"chunk=(\d+)", ready).group(1))
    for at in range(0, len(data), step):
        await k.console_bytes(data[at:at + step])
        if at + step <= len(data):
            ack = await until(r"^>\|ack|^>err")
            assert ack.startswith(">|ack"), ack
    done = await until(r"^>ok|^>err", 30)
    assert done.startswith(">ok"), done + "\n" + "\n".join(k.console[-25:])


async def test_kodeos_reaches_its_ui(exe, kodeos, tmp_path):
    k = await boot(exe, tmp_path, kodeos)
    try:
        await frame_where(k, lambda t, p: t == kd.PANEL and p[0] == 1, 60)   # the panel lit: it booted
        screen = Screen()
        await collect(k, screen, 25)
        assert screen.lit_fraction() > 0.05, f"{screen.rects} rects, {screen.lit_fraction():.3f} lit"
        before = bytes(screen.pixels)
        await click(k, kd.BTN_BOT)
        await collect(k, screen, 5)
        assert bytes(screen.pixels) != before, "BOT changed nothing on the screen"
        no_panic(k)
    finally:
        await k.stop()


async def test_kodeos_battery_and_power_off(exe, kodeos, tmp_path):
    k = await boot(exe, tmp_path, kodeos)
    try:
        await frame_where(k, lambda t, p: t == kd.PANEL and p[0] == 1, 60)   # the panel lit: it booted
        await joined_and_ready(k)                   # its console takes one command at a time
        await k.send(kd.BATTERY, bytes([15, 0]))
        k.backlog.clear()
        await asyncio.sleep(8)
        await k.console_in("bat_info")
        line = await console_line(k, r"vbat_mv=\d+", 20)      # its soc follows, a point at a time
        assert 3680 <= int(re.search(r"vbat_mv=(\d+)", line).group(1)) <= 3712, line   # 3712 at rest
        # The charger's ship mode, as the board's off: KodeOS's `sleep` and
        # `power_off` are AO_LowPower's, which the simulator's build has not.
        await k.console_in("ship_mode")
        await frame_where(k, lambda t, p: t == kd.POWER_OFF, 20)
    finally:
        await k.stop()


async def test_kodeos_left_alone_stays_alive(exe, kodeos, tmp_path):
    """Untouched for minutes - its animation over, both cores idle - kodeOS
    is still running, and its clock with it: every QTimeEvt (debounce, the
    touch poll, the rest, the console's pacing) hangs on that one tick.
    (On a first boot "Set the time" holds the rest off, so this is the idle,
    not the rest.)"""
    k = await boot(exe, tmp_path, kodeos)
    try:
        await frame_where(k, lambda t, p: t == kd.PANEL and p[0] == 1, 60)   # the panel lit: it booted
        await asyncio.sleep(20)
        assert await clock_runs(k), "QP's clock is not running after boot"
        for _ in range(18):
            await asyncio.sleep(10)
            k.backlog.clear()                      # the screen is not what this is about
            assert k.alive(), "esp-emu died:\n" + "\n".join(k.console[-30:])
            assert await clock_runs(k), "QP's clock stopped:\n" + "\n".join(k.console[-30:])
        no_panic(k)
    finally:
        await k.stop()


async def test_kodeos_takes_a_binary_payload_over_the_console(exe, kodeos, tmp_path):
    """What kcli's app-install and file-put do, over the serial port: every
    byte value is in it, newlines and NULs among them."""
    k = await boot(exe, tmp_path, kodeos)
    try:
        await console_ready(k)
        _, until = heard_from(k)
        await put_file(k, until, "/storage/payload.bin", bytes(range(256)) * 40)
        no_panic(k)
    finally:
        await k.stop()


async def test_an_app_goes_home_to_kodeos_by_the_held_button_and_by_reset(exe, kodeos, display_lvgl, tmp_path):
    """kode-emu install with the real kodeOS: the app goes into the mailbox,
    the Kode Dot resets, and kodeOS adopts it and boots into it. Then the two ways home a
    person has on the board: BOT held (the SDK's CONFIG_KODEOS_HOME_HOLD) and
    the reset (the page's Reset) - after which kodeOS boots, the app still
    installed. Both hang on the bootloader having retired the one-shot
    request before jumping into the app."""
    k = await boot(exe, tmp_path, kodeos)
    heard, until = heard_from(k)

    async def install_and_boot_it():
        heard.clear()
        r = await asyncio.to_thread(install, exe, k, display_lvgl["app_bin"])
        assert r.returncode == 0 and "resetting" in r.stderr, r.stderr
        await until("LVGL running")
        heard.clear()

    try:
        await console_ready(k)
        await install_and_boot_it()
        await k.send(kd.BUTTONS, bytes([kd.BTN_BOT]))
        await asyncio.sleep(1.0)
        await k.send(kd.BUTTONS, bytes([0]))
        await until(KODEOS_BOOTS)

        await install_and_boot_it()
        await k.send_json({"power": "reset"})
        await until(KODEOS_BOOTS)
        await until(r"kdrv\.apps apps region ready: 1 app")
        assert k.alive(), k.state
    finally:
        await k.stop()


async def test_the_way_home_keeps_the_glass_lit(exe, kodeos, display_lvgl, tmp_path):
    """An app going home to kodeOS keeps its last frame on the glass across
    the reset (kdrv_display_keep_for_restart): the video stops in the
    vertical blanking, which kdrv_display hears as on_vsync. A panel that
    never says vsync makes it give up and reset the panel instead."""
    k = await boot(exe, tmp_path, kodeos)
    heard, until = heard_from(k)
    try:
        await console_ready(k)
        r = await asyncio.to_thread(install, exe, k, display_lvgl["app_bin"])
        assert r.returncode == 0 and "resetting" in r.stderr, r.stderr
        await until("LVGL running")
        await asyncio.sleep(2)
        await k.send(kd.BUTTONS, bytes([kd.BTN_BOT]))
        await asyncio.sleep(1.0)
        await k.send(kd.BUTTONS, bytes([0]))
        line = await until(r"kaos\.display the restart: the glass")
        assert "stays lit" in line, "\n".join(l for l in k.console if "vsync" in l or "kdrv.display" in l)
        await until(KODEOS_BOOTS)
        k.backlog.clear()
        await until(r"kdrv\.apps apps region ready")
        screen = Screen()
        await collect(k, screen, 15)
        # The launcher after an app, a few icons on black: some 3 % lit.
        assert screen.lit_fraction() > 0.01, "kodeOS did not draw on the glass it kept"
        assert not any("vsync" in l for l in k.console), [l for l in k.console if "vsync" in l]
        no_panic(k)
    finally:
        await k.stop()


async def join_kode_emu(k):
    """The C5 up, join the one network it sees, as a person would once: the
    vault of a C5 that starts blank holds none."""
    await console_line(k, r"radio radio link=2\b", 90)
    await k.console_in('wifi_join ssid="kode-emu"')


async def test_an_app_gets_an_address_and_its_server_is_reachable_from_the_mac(exe, radio, tmp_path):
    """WiFi in the simulator: the C5 (Kode's firmware, in an esp-emu of its
    own) over ESP-Hosted, on esp-emu's soft AP. The app asks for WiFi and
    hears what a board on a network says - RADIO_STATE_SIG UP (2),
    WIFI_STATE_SIG GOT_IP (2) with its address - and a TCP server it opens is
    reached from the Mac through the port `kode-emu run --forward` opens."""
    port = kd.free_port()
    k = await boot(exe, tmp_path, radio, "--forward", f"{port}:7777")
    try:
        await join_kode_emu(k)
        await console_line(k, r"radio wifi state=2 ip=192\.168\.4\.\d+ enabled=1", 30)
        await console_line(k, r"radio echo listening on 7777", 20)
        reader, writer = await asyncio.open_connection("127.0.0.1", port)
        writer.write(b"hola kode\n")
        await writer.drain()
        assert await asyncio.wait_for(reader.readline(), 10) == b"hola kode\n"
        writer.close()
        no_panic(k)
    finally:
        await k.stop()


async def test_with_the_network_up_the_top_button_still_works(exe, radio, tmp_path):
    """TOP is a P4 pin (GPIO35) the board's chips drive. The network takes
    the SDIO pads and none of the others: TOP's pad stays a GPIO input
    (IO_MUX function 1, PIN_FUNC_GPIO), and an app with its network up still
    hears TOP pressed and released."""
    k = await boot(exe, tmp_path, radio)
    try:
        await join_kode_emu(k)
        await console_line(k, r"radio wifi state=2 ip=192\.168\.4\.\d+", 30)
        pad = await console_line(k, r"radio top pad fun_sel=", 10)
        assert "fun_sel=1 ie=1 oe=0" in pad, pad
        await asyncio.sleep(1)
        await click(k, kd.BTN_TOP)
        await console_line(k, r"radio button id=4 pressed=1", 10)
        await console_line(k, r"radio button id=4 pressed=0", 10)
        no_panic(k)
    finally:
        await k.stop()


async def test_with_the_c5_dead_an_app_hears_the_radio_failed(exe, radio, tmp_path):
    """`kode-emu run --no-wifi`: a board whose C5 never comes up. The app
    hears KRADIO_FAILED (4) and WIFI_STATE_SIG with no address, the wish kept."""
    k = await boot(exe, tmp_path, radio, "--no-wifi")
    try:
        await console_line(k, r"radio up; asked for the radio", 60)
        await console_line(k, r"radio radio link=4\b", 20)
        await console_line(k, r"radio wifi state=0 ip=0\.0\.0\.0 enabled=1", 20)
        no_panic(k)
    finally:
        await k.stop()


async def test_kodeos_mounts_the_card_image_and_a_file_lands_in_it(exe, kodeos, tmp_path):
    """The microSD: esp-emu's SDMMC host with a card image on the Mac in slot
    0 (`kode-emu run --sd`, made as a Mac formats a card). kodeOS mounts it
    as it would a card, and a file put on /sdcard is in the image afterwards."""
    img = tmp_path / "sd" / "card.img"
    k = await boot(exe, tmp_path, kodeos, "--sd", str(img))
    _, until = heard_from(k)
    data = b"KODE-EMU-SD " * 400 + b"\n"
    try:
        mounted = await until(r"kdrv\.sd card mounted at /sdcard")
        assert "4-bit" in mounted, mounted              # as the board's slot is wired
        await until(r"kaos\.storage sd mounted at /sdcard")
        await put_file(k, until, "/sdcard/hello.txt", data)
    finally:
        await k.stop()
    with open(img, "rb") as f:
        assert data in f.read(64 << 20), "the file is not in the card image"   # its first files are at its start


async def test_an_app_that_waits_for_the_radio_finds_its_card_mounted(exe, radio, tmp_path):
    """The card and the C5's link share the SDMMC controller on two slots
    (kode-sdk's #313): an app that mounts the card once the radio has
    settled (KodeCraft keeps its files there) finds it mounted, with the
    link up."""
    k = await boot(exe, tmp_path, radio, "--sd", str(tmp_path / "sd" / "card.img"))
    try:
        line = await console_line(k, r"radio sd mounted=", 60)
        assert "mounted=1" in line, "\n".join(k.console[-30:])
    finally:
        await k.stop()


async def time_said(k, timeout=10):
    """What kodeOS's `time` answers: its >|time line."""
    heard, _ = heard_from(k)
    await k.console_in("time")
    loop = asyncio.get_running_loop()
    end = loop.time() + timeout
    while loop.time() < end:
        said = next((l for l in heard if l.startswith(">|time")), None)
        if said:
            return said
        await asyncio.sleep(0.1)
    raise TimeoutError("no >|time; last:\n" + "\n".join(k.console[-30:]))


async def test_kodeos_learns_the_time_from_the_network(exe, kodeos, tmp_path):
    """As on the board: nothing sets the clock but the network. On
    kode-emu's (which kode-emu joins for a C5 that knows none), kodeOS asks
    it the time and knows it."""
    k = await boot(exe, tmp_path, kodeos)
    try:
        await console_line(k, r"kaos\.net the time arrived from the network", 120)
        said = await time_said(k)
        assert "state=known" in said, said
        assert f'utc="{time.gmtime().tm_year}-' in said, said
    finally:
        await k.stop()


async def test_kodeos_with_no_way_out_does_not_know_the_time(exe, kodeos, tmp_path):
    """`--no-internet`, as a review's network: no one to ask the time of, and
    a flash that never kept one, so kodeOS says so rather than make one up."""
    k = await boot(exe, tmp_path, kodeos, "--no-internet")
    try:
        await console_line(k, r"kdrv\.apps apps region ready", 60)
        assert (await time_said(k)) == ">|time state=unset"
    finally:
        await k.stop()


async def test_review_puts_a_real_app_through_kodeos(exe, kodeos, display_lvgl, tmp_path):
    """kode-emu review end to end: kodeOS boots, the app is installed and
    boots, the scenario plays, a reset brings kodeOS back, nothing crashed."""
    os_dir = tmp_path / "kodeos"
    os_dir.mkdir()
    (os_dir / "merged-binary.bin").symlink_to(kodeos["merged_bin"])
    (os_dir / "kodeos.elf").symlink_to(kodeos["elf"])
    scenario = tmp_path / "scenario.json"
    scenario.write_text(json.dumps({"steps": [
        {"expect_console": "LVGL running", "timeout_s": 30},
        {"button": "right"},
        {"screenshot": "after_right"},
    ]}))
    out = tmp_path / "out"
    from sim import env
    r = await asyncio.to_thread(subprocess.run, [str(exe), "review", str(display_lvgl["app_bin"]), str(scenario),
                                                 "--out", str(out), "--kodeos", str(os_dir)],
                                env=env(tmp_path / "cache"), capture_output=True, text=True, timeout=600)
    v = json.loads((out / "verdict.json").read_text())
    assert r.returncode == 0 and v["ok"], json.dumps(v, indent=2) + r.stderr[-2000:]
    assert [c["name"] for c in v["checks"]] == ["kodeos_boots", "installs", "app_starts",
                                                "expect_console: LVGL running", "home_by_reset", "no_crash"]
    for name in ("kodeos.png", "app.png", "after_right.png", "home.png"):
        assert (out / name).stat().st_size > 1000, name


async def test_a_project_s_app_is_installed_for_the_first_of_its_tests_alone(exe, tmp_path):
    """The next one starts with the app as kodeOS left it, and is as strict."""
    from sim import env
    project = tmp_path / "dimmer"
    shutil.copytree(Path(__file__).parent.parent / "examples" / "dimmer", project)
    test = project / "tests" / "knob-and-button.json"

    async def checks():
        r = await asyncio.to_thread(subprocess.run, [str(exe), "review", str(project), str(test), "--out", str(tmp_path / "out")],
                                    env=env(tmp_path / "cache"), capture_output=True, text=True, timeout=600)
        v = json.loads((tmp_path / "out" / "verdict.json").read_text())
        return r.returncode, [c["name"] for c in v["checks"]]

    rc, first = await checks()
    assert rc == 0 and first[:3] == ["kodeos_boots", "installs", "app_starts"]
    assert await checks() == (0, first[1:])
    asked = json.loads(test.read_text())
    test.write_text(json.dumps({**asked, "steps": [{"expect_console": "never said", "timeout_s": 1}]}))
    rc, last = await checks()
    assert rc == 1 and last[0] == "installs"


async def test_the_computer_on_the_usb_c_port_finds_kodeos_s_own_usb(exe, kodeos, tmp_path):
    """The USB-C port is esp-emu's (1.3.0): kodeOS's own TinyUSB runs on the
    P4's USB-OTG, and kode-emu is the computer on the cable, over the
    co-simulation's USB host. Plugged in, it enumerates kodeOS's dock
    console: a CDC-ACM device, "Kode" "Dot"."""
    k = await boot(exe, tmp_path, kodeos)
    try:
        await console_line(k, r"kdrv\.apps apps region ready", 60)
        await k.send_json({"usb": {"cmd": "plug"}})
        loop = asyncio.get_running_loop()
        end = loop.time() + 30
        while loop.time() < end and (k.usb.get("device") or {}).get("product") != "Dot":
            await asyncio.sleep(0.2)
        dev = k.usb.get("device") or {}
        assert dev.get("product") == "Dot", json.dumps(k.usb)[:2000]
        config = next((l for l in k.usb.get("log", []) if "SET_CONFIGURATION 1" in l), "")
        # Its two interfaces: CDC control (2, 2, 0) and CDC data (10, 0, 0).
        assert "(2, 2, 0)" in config and "(10, 0, 0)" in config, k.usb.get("log")
    finally:
        await k.stop()


async def test_with_the_computer_plugged_in_the_console_goes_through_kodeos_s_usb_serial_port(exe, kodeos, tmp_path):
    """With a computer on the cable, kodeOS's dock console is a serial port
    to it, and the console's input goes through that port: USB's pace and
    its flow control, so a file_put of 40 KB arrives whole and fast, where
    the USB-Serial/JTAG takes it 64 bytes at a time (esp-emulator#86)."""
    k = await boot(exe, tmp_path, kodeos)
    try:
        await console_line(k, r"kdrv\.apps apps region ready", 60)
        await k.send_json({"usb": {"cmd": "plug"}})
        loop = asyncio.get_running_loop()
        end = loop.time() + 30
        while loop.time() < end and k.usb.get("stage") != "serial":
            await asyncio.sleep(0.2)
        assert k.usb.get("stage") == "serial", json.dumps(k.usb)[:2000]
        assert any("a serial port" in l for l in k.usb.get("log", [])), k.usb.get("log")
        await console_ready(k)
        _, until = heard_from(k)
        data = bytes(range(256)) * 160
        t0 = time.monotonic()
        await put_file(k, until, "/storage/cdc.bin", data)
        took = time.monotonic() - t0
        print(f"\nfile_put through the USB serial port: {len(data)} bytes in {took:.2f} s")
        no_panic(k)
    finally:
        await k.stop()


async def joined_and_ready(k):
    """kode-emu joins its network for a C5 that knows none: the console is
    that command's until it answers."""
    await console_line(k, r"kaos\.radio joined 'kode-emu'", 90)
    await console_ready(k)


C5_RS = Path(__file__).parent.parent / "crates" / "kode-emu" / "src" / "c5.rs"


async def test_kodeos_finds_the_c5_running_kode_c5_s_pinned_release(exe, kodeos, tmp_path):
    """The C5 runs kode_slave_c5 at kode-emu's pin (c5.rs, C5_VERSION), whose
    image carries its release: kodeOS reads it over the link, and finds it
    new enough for itself."""
    k = await boot(exe, tmp_path, kodeos)
    try:
        await joined_and_ready(k)
        await k.console_in("info")
        pin = re.search(r'C5_VERSION: &str = "v([^"]+)"', C5_RS.read_text())[1]
        await console_line(k, rf'>\|fw kodeos=\S+ c5="{re.escape(pin)}" c5_min=\S+ c5_fit=yes', 30)
        no_panic(k)
    finally:
        await k.stop()


async def test_kodeos_s_infrared_goes_out_comes_back_and_is_deaf_from_afar(exe, kodeos, tmp_path):
    """The emitters are on the C5 (its own firmware's RMT, a 38 kHz carrier
    on IO24): kode-emu says the NEC frame kodeOS sent, with its carrier.
    kodeOS's own test, which listens to its own light, passes. And what
    somebody sends at another carrier is not heard from far."""
    k = await boot(exe, tmp_path, kodeos)
    try:
        await joined_and_ready(k)
        await k.console_in("ir_send addr=4 cmd=8")
        await console_line(k, r"\[kode-emu\] IR out: NEC addr=0x0004 cmd=0x0008$", 30)
        await asyncio.sleep(1)                      # its receiver still hears the end of it
        await k.console_in("test component=ir")
        await console_line(k, r"came back exactly", 60)
        await k.send_json({"ir": {"signal": "raw 56000 2400 600 1200", "metres": 15}})
        await console_line(k, r"IR in: .* at 56\.0 kHz, which its receiver does not hear from 15 m", 30)
        no_panic(k)
    finally:
        await k.stop()


@pytest.fixture(scope="module")
def ir_remote(exe, kode_sdk):
    return firmware(exe, kode_sdk / "examples" / "ir_remote", sdk=kode_sdk)


async def test_a_remote_s_key_is_learned_and_sent_back_by_kode_sdk_s_ir_remote(exe, ir_remote, tmp_path):
    """kode-sdk's ir_remote, as a person uses it: TOP listens (a capture, as
    kode_ir_receive() asks AO_Ir for one), a remote's NEC frame played into
    the C5's receiver is learned, and BOT sends it back out of the emitters,
    where kode-emu reads it."""
    k = await boot(exe, tmp_path, ir_remote)
    try:
        await console_line(k, r"ir_remote up;", 60)
        await click(k, kd.BTN_TOP)
        await console_line(k, r"ir_remote listening for", 30)
        # The capture asks for the C5's link and waits for it: the receiver
        # is armed once it is up.
        await console_line(k, r"kdrv\.radio link up", 90)
        await asyncio.sleep(2)
        await k.send_json({"ir": {"nec": {"addr": 0x00FF, "cmd": 0x40BF}}})
        await console_line(k, r"learned NEC addr=0x00FF cmd=0x40BF", 30)
        await click(k, kd.BTN_BOT)
        await console_line(k, r"\[kode-emu\] IR out: NEC addr=0x00ff cmd=0x40bf", 30)
        no_panic(k)
    finally:
        await k.stop()


@pytest.fixture(scope="module")
def ble_peripheral(exe, kode_sdk):
    return firmware(exe, kode_sdk / "examples" / "ble_peripheral", sdk=kode_sdk)


async def test_a_phone_finds_connects_to_and_reads_kode_sdk_s_ble_peripheral(exe, ble_peripheral, tmp_path):
    """The Kode Dot's Bluetooth is its C5's controller, which esp-emu hands to
    kode-emu's phone (Bumble's virtual link): the phone sees ble_peripheral
    advertise, connects, reads its name and finds its service. Its
    characteristics are a paired phone's: unpaired, a subscription is
    refused, as on the board."""
    k = await boot(exe, tmp_path, ble_peripheral)
    try:
        await console_line(k, r"kdrv\.ble advertising as 'Kode BLE demo'", 120)
        await k.send_json({"ble": {"cmd": "scan", "on": True}})
        # Its name is in the scan response, which Bumble's link does not
        # carry: the phone reads it from GAP once connected.
        adv = await k.ble_event("adv", 30)
        await k.send_json({"ble": {"cmd": "connect", "address": adv["address"]}})
        gatt = await k.ble_event("gatt", 30)
        assert gatt["name"] == "Kode BLE demo", gatt
        chars = {c["uuid"].lower(): c for s in gatt["services"] for c in s["chars"]}
        count = chars["8f3c0002-5b7e-4a52-9d2e-6b1f0c7a4e21"]
        led = chars["8f3c0003-5b7e-4a52-9d2e-6b1f0c7a4e21"]
        assert "notify" in count["props"] and "write" in led["props"], gatt
        await k.send_json({"ble": {"cmd": "subscribe", "handle": count["handle"]}})
        refused = await k.ble_event("error", 30)
        assert "INSUFFICIENT_AUTHENTICATION" in refused["what"], refused
        no_panic(k)
    finally:
        await k.stop()


async def test_kodeos_shows_a_code_and_the_phone_asks_for_it(exe, kodeos, tmp_path):
    """Pairing as a phone does: kodeOS opens its time to pair (ble_pair) and
    shows a code on the glass, which it never logs; the phone, KeyboardOnly,
    asks the page for it. A wrong code does not pair. (The right one is on
    the screen: typed there, the phone pairs and reaches kodeOS's console.)"""
    k = await boot(exe, tmp_path, kodeos)
    try:
        await console_line(k, r"kdrv\.ble address", 120)
        await console_ready(k)
        await k.console_in("ble_pair")
        await console_line(k, r"a new device may pair", 30)
        await k.send_json({"ble": {"cmd": "scan", "on": True}})
        adv = await k.ble_event("adv", 30)
        await k.send_json({"ble": {"cmd": "connect", "address": adv["address"]}})
        await k.ble_event("gatt", 30)
        await k.send_json({"ble": {"cmd": "pair"}})
        await k.ble_event("passkey_request", 30)
        await k.send_json({"ble": {"cmd": "passkey", "value": 1}})
        await k.ble_event("error", 30, lambda e: "pair" in e["what"].lower() or "smp" in e["what"].lower())
        assert not any(e.get("ev") == "paired" for e in k.ble), k.ble
        no_panic(k)
    finally:
        await k.stop()


# The project's app says who it is as it starts, as every app does; its
# screen says nothing (kode_screen no longer brings LVGL up).
APP_OPENS = r"kode j3_demo \d+ \(.*\), an app"


async def test_a_project_s_app_runs_on_the_official_kodeos_and_a_reset_goes_back_to_it(exe, kode_sdk, tmp_path):
    """kode-emu run on a project (examples/j3-demo): the official kodeOS, the
    newest release's factory pack, boots, and the project's app is built and
    installed into it as on the board, and opened. Its bench.json is what J3
    starts with: Espressif's button, potentiometer and servo, and kode-emu's
    own LED, which shows the PWM the app drives on its pin; the knob turned
    dims it. The Code tab's Run, after a file is saved, builds the app again
    and installs it the same way. The card goes in while the app runs; the
    reset goes back to kodeOS, the app kept in its launcher."""
    project = tmp_path / "j3-demo"
    shutil.copytree(Path(__file__).parent.parent / "examples" / "j3-demo", project)
    k = await boot(exe, tmp_path, None, "--sdk", str(kode_sdk), "--no-wifi", project=project, timeout=600)
    heard, until = heard_from(k)
    try:
        await until(KODEOS_BOOTS, 120)
        await until(APP_OPENS, 120)
        await part_shows(k, "led", "brightness", "0.50", 30)
        await k.send_json({"part": {"name": "knob", "input": "set:position=20"}})
        await part_shows(k, "led", "brightness", "0.20", 20)
        await part_shows(k, "servo", "driven", "true", 20)
        base = f"http://127.0.0.1:{k.sim.port}/api/project"
        info = await (await k.session.get(base)).json()
        assert info["app"] == "firmware/j3_demo" and "firmware/j3_demo/main/j3_demo_main.c" in info["files"]
        main = "firmware/j3_demo/main/j3_demo_main.c"
        text = await (await k.session.get(f"{base}/file", params={"path": main})).text()
        saved = await k.session.put(f"{base}/file", params={"path": main}, data=text.replace('"J3 demo")', '"Run again")'))
        assert (await saved.json())["ok"]
        heard.clear()
        ran = await k.session.post(f"{base}/run")
        assert (await ran.json()).get("ok"), await ran.text()
        await until(r"\[kode-emu\] built: installing it into kodeOS", 10)
        await until(KODEOS_BOOTS, 60)
        await until(APP_OPENS, 60)
        await part_shows(k, "led", "brightness", "0.20", 30)
        # The card goes in while the app runs (esp-emu's `sd insert`), as
        # into a board that is on: nothing restarts, the app goes on.
        heard.clear()
        await k.send_json({"sd": True})
        await until(r"SD card: .*card\.img", 10)
        await k.send_json({"part": {"name": "knob", "input": "set:position=60"}})
        await part_shows(k, "led", "brightness", "0.60", 20)
        assert not any(re.search(KODEOS_BOOTS, l) for l in heard), "the card restarted the Kode Dot"
        await k.send_json({"power": "reset"})
        await until(KODEOS_BOOTS, 60)
        # kodeOS's own console, its app manager: the app is one of its apps.
        await console_ready(k, timeout=90)
        heard.clear()
        before = len(k.console)
        await k.console_in("app_list")
        await until(r"^>ok|^>err", 30)
        listed = k.console[before:]
        assert any(re.search(r"(?i)j3", l) for l in listed), "\n".join(listed)
        assert k.alive(), k.state
        no_panic(k)
    finally:
        await k.stop()
