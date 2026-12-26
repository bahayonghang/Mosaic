"""Synthetic, pitched desktop surfaces. No dependency on a real monitor or user content."""
import unittest

from brush_display import Witnesses, Unavailable, decode_marker, display_ns


class DisplayedPrefix(unittest.TestCase):
    def test_marker_cannot_substitute_for_pixels_or_skip_a_bend(self):
        # 24 px stride padding: using width*4 instead of pitch samples another row.
        pitch = 104 * 4
        data = bytearray(48 * pitch)
        witnesses = Witnesses([[1, 20, 15], [50, 33, 20], [100, 49, 29]], [0, 0, 98, 48], 96)
        witnesses.calibrate(data, pitch)

        def paint(x, y, value):
            for row in range(y - 1, y + 2):
                start = row * pitch + 4 * (x - 1)
                data[start:start + 12] = bytes([value, value, value, 255]) * 3

        self.assertFalse(witnesses.matches(1, data, pitch))
        paint(20, 15, 97)
        self.assertTrue(witnesses.matches(1, data, pitch))
        paint(49, 29, 82)
        self.assertFalse(witnesses.matches(100, data, pitch))
        paint(33, 20, 140)
        self.assertTrue(witnesses.matches(100, data, pitch))
        paint(20, 15, 0)
        self.assertFalse(witnesses.matches(100, data, pitch))

    def test_cursor_or_one_changed_pixel_is_not_redaction(self):
        data = bytearray(40 * 40 * 4)
        witnesses = Witnesses([[3, 20, 20]], [0, 0, 40, 40], 96)
        witnesses.calibrate(data, 160)
        data[3280:3284] = bytes([255] * 4)
        self.assertFalse(witnesses.matches(3, data, 160))
        self.assertFalse(witnesses.matches(2, data, 160))

    def test_unrelated_bright_overlay_and_untextured_probes_are_not_evidence(self):
        data = bytearray(48 * 160)
        witnesses = Witnesses([[1, 12, 12], [2, 12, 12]], [0, 0, 40, 48], 96)
        witnesses.calibrate(data, 160)
        data[:] = b'\xff' * len(data)
        self.assertFalse(witnesses.matches(2, data, 160))
        data[:] = b'\x80' * len(data)
        self.assertTrue(witnesses.matches(2, data, 160))
        with self.assertRaises(Unavailable):
            witnesses.calibrate(data, 160)

    def test_marker_uses_both_reference_cells_and_fractional_dpi(self):
        pitch = 640
        data = bytearray(24 * pitch)
        # 150% DPI, 5 DIP cells starting at (4,4); establish 0x8005, LSB first.
        for x in [9, 24, 39, 137]:
            start = 9 * pitch + x * 4
            data[start:start + 3] = b'\xe0' * 3
        self.assertEqual(decode_marker(data, pitch, 144), 0x8005)
        data[9 * pitch + 36:9 * pitch + 39] = b'\x10' * 3
        self.assertIsNone(decode_marker(data, pitch, 144))

    def test_no_pristine_samples_or_offscreen_probe_is_unverified(self):
        for probes in ([], [[1, 20, 20], [2, 9, 9]]):
            with self.assertRaises(Unavailable):
                Witnesses(probes, [10, 10, 100, 100], 120)

    def test_qpc_ticks_never_round_to_clock_or_callback_time(self):
        self.assertEqual(display_ns(999_999_999_999_999, 10_000_000), 99_999_999_999_999_900)
        with self.assertRaises(Unavailable):
            display_ns(0, 10_000_000)


if __name__ == '__main__':
    unittest.main()
