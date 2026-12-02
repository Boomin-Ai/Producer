"""Keep complete DTLS records together on aiortc 1.14's OpenSSL memory BIO."""
from aiortc.rtcdtlstransport import RTCDtlsTransport
from OpenSSL import SSL


def record_datagrams(flight, target_size=1200):
    """Coalesce complete DTLS 1.2 records up to the normal WebRTC datagram size."""
    start = offset = 0
    while offset < len(flight):
        header_end = offset + 13
        if header_end > len(flight):
            raise ValueError("Incomplete outbound DTLS record header")
        end = header_end + int.from_bytes(flight[offset+11:header_end], "big")
        if end > len(flight):
            raise ValueError("Incomplete outbound DTLS record payload")
        if offset > start and end - start > target_size:
            yield bytes(flight[start:offset])
            start = offset
        offset = end
    if start < offset:
        yield bytes(flight[start:offset])


async def flush_records(transport):
    # aiortc reads at most 1500 bytes from this byte-stream BIO, then sends
    # that prefix over UDP. A longer ClientHello can end mid-record.
    flight = bytearray()
    while True:
        try:
            data = transport._ssl.bio_read(65536)
        except SSL.WantReadError:
            break
        if not data:
            break
        flight.extend(data)
    for datagram in record_datagrams(flight):
        await transport.transport._send(datagram)
        transport._RTCDtlsTransport__tx_bytes += len(datagram)
        transport._RTCDtlsTransport__tx_packets += 1


def install():
    RTCDtlsTransport._write_ssl = flush_records
