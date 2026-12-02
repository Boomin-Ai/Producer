import asyncio
from pathlib import Path

from aiortc import RTCConfiguration, RTCPeerConnection
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "crates/production-runtime/desktop/native/producer-rtc"))
from studio_dtls import install, record_datagrams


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

class Handshake(unittest.IsolatedAsyncioTestCase):
    async def test_actual_dtls_data_channel_round_trip(self):
        install()
        config = RTCConfiguration(iceServers=[])
        host, guest = RTCPeerConnection(config), RTCPeerConnection(config)
        received = asyncio.get_running_loop().create_future()
        channel = host.createDataChannel("rtc-package-check")
        @guest.on("datachannel")
        def guest_channel(remote):
            remote.on("message", lambda message: remote.send(message))
        channel.on("open", lambda: channel.send("Studio media peer ready"))
        channel.on("message", received.set_result)
        try:
            await host.setLocalDescription(await host.createOffer())
            await guest.setRemoteDescription(host.localDescription)
            await guest.setLocalDescription(await guest.createAnswer())
            await host.setRemoteDescription(guest.localDescription)
            self.assertEqual(await asyncio.wait_for(received,10), "Studio media peer ready")
        finally:
            await asyncio.gather(host.close(), guest.close())



if __name__ == "__main__":
    unittest.main()
