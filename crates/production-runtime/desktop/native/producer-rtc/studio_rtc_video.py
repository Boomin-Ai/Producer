"""Low-latency H.264 program return using the same encoders as Studio outputs."""
from fractions import Fraction

import av
from aiortc import RTCRtpSender
from aiortc import codecs
from aiortc.codecs.h264 import H264Encoder


class ProgramH264(H264Encoder):
    def __init__(self):
        super().__init__()
        self.backend = "h264_nvenc"

    def _open(self, frame):
        codec = av.CodecContext.create(self.backend, "w")
        codec.width, codec.height = frame.width, frame.height
        codec.framerate, codec.time_base = Fraction(30, 1), Fraction(1, 30)
        codec.bit_rate = self.target_bitrate
        codec.pix_fmt = "bgra" if self.backend == "h264_nvenc" and frame.format.name == "bgra" else "yuv420p"
        codec.max_b_frames = 0
        codec.gop_size = 60
        codec.profile = "Baseline"
        if self.backend == "h264_nvenc":
            codec.options = {"preset":"p1", "tune":"ull", "zerolatency":"1", "delay":"0", "forced-idr":"1"}
        else:
            codec.thread_count = 2
            codec.options = {"preset":"ultrafast", "tune":"zerolatency", "sc_threshold":"0"}
        codec.open()
        return codec

    def _encode_frame(self, frame, force_keyframe):
        codec = self.codec
        # FFmpeg applies NVENC bitrate changes to the open hardware session on
        # the next encode. REMB often changes several times during guest join.
        if (codec is not None and self.backend == "h264_nvenc"
                and abs(self.target_bitrate - codec.bit_rate) > codec.bit_rate * .1):
            codec.bit_rate = self.target_bitrate
        if (codec is None or codec.width != frame.width or codec.height != frame.height
                or abs(self.target_bitrate - codec.bit_rate) > codec.bit_rate * .1):
            try:
                self.codec = self._open(frame)
            except (av.FFmpegError, av.codec.codec.UnknownCodecError):
                if self.backend != "h264_nvenc":
                    raise
                self.backend = "libx264"
                self.codec = self._open(frame)
            force_keyframe = True
        return super()._encode_frame(frame, force_keyframe)


def configure(peer):
    # The aiortc 1.14 H.264 packetizer retains its normal keyframe/REMB controls.
    # Keep every supported codec as fallback when the guest does not offer H.264.
    codecs.H264Encoder = ProgramH264
    available = RTCRtpSender.getCapabilities("video").codecs
    ordered = sorted(available, key=lambda codec: codec.mimeType.lower() != "video/h264")
    for transceiver in peer.getTransceivers():
        if transceiver.kind == "video":
            transceiver.setCodecPreferences(ordered)
