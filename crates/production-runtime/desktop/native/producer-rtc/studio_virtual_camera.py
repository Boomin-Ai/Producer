"""Publish NV12 frames to the existing Producer DirectShow camera queue."""
import ctypes
import mmap
import struct
import sys
import time

import av
import numpy as np


def publish(source, width, height):
    stride = (32 + width * height * 3 // 2 + 31) & ~31
    offsets = [96 + i * stride for i in range(3)]
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    from ctypes import wintypes
    kernel.CreateFileMappingW.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD,
                                         wintypes.DWORD, wintypes.DWORD, wintypes.LPCWSTR]
    kernel.CreateFileMappingW.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    name = "OBSVirtualCamVideo"
    size = 96 + 3 * stride
    handle = kernel.CreateFileMappingW(ctypes.c_void_p(-1), None, 4, 0, size, name)
    error = ctypes.get_last_error()
    if not handle:
        raise ctypes.WinError(error)
    try:
        if error == 183:
            raise RuntimeError("Another virtual camera is using the video queue")
        with mmap.mmap(-1, size, tagname=name) as queue:
            struct.pack_into("<9I4xQ", queue, 0, 0, 0, 1, *offsets, 0, width, height, 333333)
            print("READY", flush=True)
            index = 0
            try:
                while header := source.read(8):
                    w, h = struct.unpack("<II", header)
                    if not (0 < w <= 4096 and 0 < h <= 4096 and w * h <= 8847360):
                        raise ValueError("Invalid program size")
                    pixels = source.read(w*h*4)
                    frame = av.VideoFrame.from_numpy_buffer(
                        np.frombuffer(pixels, np.uint8).reshape(h,w,4), format="bgra")
                    nv12 = frame.reformat(width=width,height=height,format="nv12")
                    index = (index + 1) & 0xffffffff
                    start = offsets[index % 3]
                    struct.pack_into("<I", queue, 0, index)
                    struct.pack_into("<Q", queue, start, time.monotonic_ns())
                    start += 32
                    for plane, rows in zip(nv12.planes, (height, height//2)):
                        data = np.frombuffer(plane,np.uint8).reshape(rows,plane.line_size)
                        end = start + width*rows
                        queue[start:end] = data[:,:width].tobytes()
                        start = end
                    struct.pack_into("<II", queue, 4, index, 2)
            finally:
                struct.pack_into("<I", queue, 8, 3)
    finally:
        kernel.CloseHandle(handle)
