from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "crates/production-runtime/desktop/native/producer-rtc"))
from studio_dtls import record_datagrams


def record(size):
    return bytes.fromhex("16fefd") + bytes(8) + size.to_bytes(2, "big") + bytes(size)


class Flights(unittest.TestCase):
    def test_dtls_client_hello_flight_over_ethernet_mtu(self):
        records = [record(243)] * 6 + [record(107)]
        packets = list(record_datagrams(b"".join(records)))
        self.assertEqual(packets, [b"".join(records[:4]), b"".join(records[4:])])

    def test_single_large_record_stays_intact(self):
        one = record(1900)
        self.assertEqual(list(record_datagrams(one + record(0))), [one, record(0)])

    def test_truncated_records_are_rejected(self):
        for partial in (bytes(8), record(200)[:-1]):
            with self.assertRaises(ValueError):
                list(record_datagrams(partial))


if __name__ == "__main__":
    unittest.main()
