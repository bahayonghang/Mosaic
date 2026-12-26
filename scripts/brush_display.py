"""Opt-in, foreground Windows witness for the synthetic brush benchmark only.

DXGI Desktop Duplication supplies a compositor timestamp and the pixels of that
same desktop update. Map only the benchmark viewport, discard it on every frame,
and return no desktop pixels, coordinates, process handles or identifying data.
"""
import ctypes as c
import json
import sys
import time
import uuid
from contextlib import ExitStack, contextmanager
from functools import cache
from pathlib import Path
from subprocess import Popen


class Unavailable(Exception):
    """A missing observation cannot certify a latency threshold."""


def display_ns(ticks, frequency):
    if ticks <= 0 or frequency <= 0:
        raise Unavailable('missing display clock')
    return ticks * 1_000_000_000 // frequency


def decode_marker(data, pitch, dpi):
    # Sample cell centres, not antialiased edges. Reject occluded or ambiguous cells.
    scale = dpi / 96
    row = int(6.5 * scale) * pitch
    levels = []
    for i in range(18):
        p = row + 4 * int((6.5 + 5 * i) * scale)
        levels.append(sum(data[p:p + 3]) // 3)
    light, dark, *bits = levels
    if light - dark < 96 or any(min(abs(b - light), abs(b - dark)) > 32 for b in bits):
        return None
    return sum(1 << i for i, b in enumerate(bits) if b > (light + dark) // 2)


class Witnesses:
    """Keep the pristine 3x3 patches only. Check the path, not just its tip."""

    def __init__(self, probes, viewport, dpi):
        left, top, width, height = viewport
        self.points = []
        scale = dpi / 96
        for seq, x, y in probes:
            x, y = int((x - left) * scale), int((y - top) * scale)
            if not (1 <= x < int(width * scale) - 1 and 1 <= y < int(height * scale) - 1):
                raise Unavailable('offscreen brush witness')
            self.points.append((seq, x, y))
        if not self.points or self.points != sorted(self.points, key=lambda p: p[0]):
            raise Unavailable('missing or unordered brush witnesses')

    def calibrate(self, data, pitch):
        # The striped synthetic texture mosaics to neutral grey. Only use
        # pristine samples outside that range. Ignore repeats at subpixel steps.
        self.samples = []
        self.pitch = pitch
        seen = set()
        for seq, x, y in self.points:
            if (x, y) in seen:
                continue
            seen.add((x, y))
            patch = []
            for row in (y - 1, y, y + 1):
                for col in (x - 1, x, x + 1):
                    pos = row * pitch + 4 * col
                    if abs(data[pos] - 127) >= 56:
                        patch.append(pos)
            if len(patch) >= 4:
                self.samples.append((seq, patch))
        if not self.samples or self.samples[0][0] != self.points[0][0]:
            raise Unavailable('no contrast at first dot')

    def matches(self, prefix, data, pitch):
        if pitch != self.pitch:
            raise Unavailable('desktop pitch changed')
        if prefix < self.samples[0][0]:
            return False
        for seq, patch in self.samples:
            if seq > prefix:
                break
            changed = 0
            for pos in patch:
                if (80 <= data[pos] <= 174 and 80 <= data[pos + 1] <= 174
                        and 80 <= data[pos + 2] <= 174):
                    changed += 1
                    if changed >= 4:
                        break
            else:
                return False
        return True


# Windows SDK dxgi1_2.h and d3d11.h. COM slots include IUnknown. All pointer
# arguments are explicitly pointer-sized, including across the Win64 ABI.
P, U, HR = c.c_void_p, c.c_uint32, c.c_int32


class FrameInfo(c.Structure):
    _fields_ = [('present', c.c_int64), ('mouse', c.c_int64), ('accumulated', U),
                ('coalesced', U), ('masked', U), ('pointer', U * 3),
                ('metadata_size', U), ('shape_size', U)]


class Mapped(c.Structure):
    _fields_ = [('data', P), ('pitch', U), ('depth_pitch', U)]


class OutputDesc(c.Structure):
    _fields_ = [('name', c.c_wchar * 32), ('rect', c.c_int32 * 4),
                ('attached', U), ('rotation', U), ('monitor', P)]


@cache
def _signature(result, types):
    return c.WINFUNCTYPE(result, P, *types)


def _method(obj, slot, result, *types):
    table = c.cast(obj, c.POINTER(c.POINTER(P)))[0]
    return _signature(result, types)(table[slot])


def _check(hr):
    if hr < 0:
        raise Unavailable(f'DXGI HRESULT {hr & 0xffffffff:#010x}')


def _own(stack, obj):
    if not obj:
        raise Unavailable('missing DXGI interface')
    stack.callback(_method(obj, 2, U), obj)  # IUnknown::Release
    return obj


def _interface(stack, obj, iid):
    result = P()
    guid = (c.c_ubyte * 16).from_buffer_copy(uuid.UUID(iid).bytes_le)
    _check(_method(obj, 0, HR, P, P)(obj, guid, c.byref(result)))
    return _own(stack, result)


def _output(stack, device, area):
    dxgi = _interface(stack, device, '54ec77fa-1377-44e6-8c32-88fd5f44c84c')
    adapter = P()
    _check(_method(dxgi, 7, HR, P)(dxgi, c.byref(adapter)))  # GetAdapter
    _own(stack, adapter)
    output, desc = P(), OutputDesc()
    _check(_method(adapter, 7, HR, U, P)(adapter, 0, c.byref(output)))  # EnumOutputs
    _own(stack, output)
    _check(_method(output, 7, HR, P)(output, c.byref(desc)))  # GetDesc
    left, top, right, bottom = desc.rect
    x, y, width, height = area
    if (left or top or desc.rotation != 1 or not desc.attached or x < 0 or y < 0
            or x + width > right or y + height > bottom):
        raise Unavailable('use the unrotated primary display with the whole viewport visible')
    output1 = _interface(stack, output, '00cddea8-939b-4b83-a340-a685226666cc')
    duplicate = P()
    _check(_method(output1, 22, HR, P, P)(output1, device, c.byref(duplicate)))
    return _own(stack, duplicate)


class Desktop:
    def __init__(self, stack, area):
        device, context = P(), P()
        create = c.WinDLL('d3d11').D3D11CreateDevice
        create.argtypes = [P, U, P, U, P, U, U, P, P, P]
        _check(create(None, 1, None, 0x20, None, 0, 7, c.byref(device), None, c.byref(context)))
        _own(stack, device)
        self.context = _own(stack, context)
        self.dup = _output(stack, device, area)
        x, y, w, h = area
        self.height = h
        self.box = (U * 6)(x, y, 0, x + w, y + h, 1)
        # D3D11_TEXTURE2D_DESC: BGRA8_UNORM, single sample, STAGING, CPU_ACCESS_READ.
        desc = (U * 11)(w, h, 1, 1, 87, 1, 0, 3, 0, 0x20000, 0)
        staging = P()
        _check(_method(device, 5, HR, P, P, P)(device, desc, None, c.byref(staging)))
        self.staging = _own(stack, staging)
        frequency = c.c_int64()
        if not c.WinDLL('kernel32').QueryPerformanceFrequency(c.byref(frequency)):
            raise Unavailable('QPC unavailable')
        self.frequency = frequency.value

    @contextmanager
    def frame(self):
        info, resource = FrameInfo(), P()
        acquire = _method(self.dup, 8, HR, U, P, P)
        hr = acquire(self.dup, 100, c.byref(info), c.byref(resource))
        if hr & 0xffffffff == 0x887a0027:  # DXGI_ERROR_WAIT_TIMEOUT, e.g. idle
            yield None
            return
        _check(hr)
        with ExitStack() as held:
            held.callback(_method(self.dup, 14, HR), self.dup)  # ReleaseFrame
            _own(held, resource)
            if not info.present:  # mouse-plane update only, not a presented frame
                yield None
                return
            if info.masked:
                raise Unavailable('masked desktop')
            texture = _interface(held, resource, '6f15aaf2-d208-4e89-9ab4-489535d34f9c')
            ctx = self.context
            copy = _method(ctx, 46, None, P, U, U, U, U, P, U, P)  # CopySubresourceRegion
            copy(ctx, self.staging, 0, 0, 0, 0, texture, 0, self.box)
            mapped = Mapped()
            _check(_method(ctx, 14, HR, P, U, U, U, P)(ctx, self.staging, 0, 1, 0, c.byref(mapped)))
            held.callback(_method(ctx, 15, None, P, U), ctx, self.staging, 0)  # Unmap
            pixels = (c.c_ubyte * (mapped.pitch * self.height)).from_address(mapped.data)
            yield display_ns(info.present, self.frequency), pixels, mapped.pitch, info.accumulated


def _position(user, hwnd, viewport):
    if user.GetForegroundWindow() != hwnd.value or user.IsIconic(hwnd):
        raise Unavailable('benchmark is not foreground')
    dpi = user.GetDpiForWindow(hwnd)
    point = (c.c_int32 * 2)()
    if not dpi or not user.ClientToScreen(hwnd, point):
        raise Unavailable('unknown window mapping')
    x, y, w, h = (int(v * dpi / 96) for v in viewport)
    if w < dpi or h < 10 * dpi / 96:
        raise Unavailable('invalid viewport size')
    return dpi, (point[0] + x, point[1] + y, w, h)


def _record(directory, process, ready, result, stack):
    user = c.WinDLL('user32')
    user.GetForegroundWindow.restype = P
    user.SetThreadDpiAwarenessContext.restype = P
    previous = user.SetThreadDpiAwarenessContext(P(-4))  # PER_MONITOR_AWARE_V2
    if not previous:
        raise Unavailable('per-monitor DPI unavailable')
    stack.callback(user.SetThreadDpiAwarenessContext, P(previous))
    hwnd, viewport = P(ready['hwnd']), ready['viewport']
    pid = U()
    user.GetWindowThreadProcessId(hwnd, c.byref(pid))
    if not hwnd or pid.value != process.pid:
        raise Unavailable('window is not the synthetic process')
    dpi, area = _position(user, hwnd, viewport)
    user.GetDC.restype = P
    dc = P(user.GetDC(None))
    if not dc:
        raise Unavailable('missing display context')
    try:
        hz = c.WinDLL('gdi32').GetDeviceCaps(dc, 116)  # VREFRESH
    finally:
        user.ReleaseDC(None, dc)
    result.update(dpi=dpi, refresh_hz=hz, viewport=list(area[2:]))
    if hz != 60:
        raise Unavailable('60 Hz display required')
    witnesses = Witnesses(ready['probes'], viewport, dpi)
    desktop = Desktop(stack, area)
    # Acquire the pristine frame before releasing the independent input producer.
    deadline = time.monotonic() + 10
    running = False
    frames = result['frames']
    while process.poll() is None and not (directory / 'trial.json').exists():
        if time.monotonic() >= deadline:
            raise Unavailable('display drain timed out' if running else 'no pristine reference frame')
        with desktop.frame() as update:
            if update is None:
                continue
            ns, pixels, pitch, accumulated = update
            if (directory / 'trial.json').exists():
                break
            if _position(user, hwnd, viewport) != (dpi, area):
                raise Unavailable('viewport moved during capture')
            seq = decode_marker(pixels, pitch, dpi)
            if not running:
                if seq == 0:
                    witnesses.calibrate(pixels, pitch)
                    (directory / 'go').touch()
                    # Unoptimized Debug can take longer than a refresh per input.
                    deadline = time.monotonic() + 3 * 3600
                    running = True
                continue
            if seq is None or (frames and seq < frames[-1]['seq']):
                raise Unavailable('occluded or regressing marker')
            if not seq:
                continue
            if accumulated > 1:
                raise Unavailable('desktop observer missed updates')
            if frames and frames[-1]['seq'] == seq and frames[-1]['pixels_ok']:
                continue
            if len(frames) >= 16_384:
                raise Unavailable('desktop observation overflow')
            frames.append(dict(seq=seq, display_ns=ns, pixels_ok=witnesses.matches(seq, pixels, pitch)))
    if not frames:
        raise Unavailable('no measured desktop change')


def observe(directory: Path, process: Popen) -> dict:
    result = dict(method='dxgi-duplication-qpc-v1', frames=[], reason=None,
                  dpi=None, refresh_hz=None, viewport=None)
    try:
        if sys.platform != 'win32':
            raise Unavailable('Windows desktop required')
        ready = directory / 'ready.json'
        # Warm-up is separate and drains before the pristine reference frame.
        deadline = time.monotonic() + 3600
        while not ready.exists():
            if process.poll() is not None or time.monotonic() >= deadline:
                raise Unavailable('synthetic window not ready')
            time.sleep(0.02)
        with ExitStack() as stack:
            _record(directory, process, json.loads(ready.read_text(encoding='utf-8')), result, stack)
    except Unavailable as exc:
        result['reason'] = str(exc)
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as exc:
        result['reason'] = f'display capture unavailable: {type(exc).__name__}'
    finally:
        if not (directory / 'go').exists():
            (directory / 'go').touch()
    return result
