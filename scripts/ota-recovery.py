#!/usr/bin/env python3
"""Take the recovery partition out of an Android A/B OTA package.

A full package is an 8 GiB zip whose payload.bin holds every partition.
This reads the zip's central directory and the payload's manifest, then
only the compressed blobs the recovery partition is made of. A URL is read
with HTTP range requests, so such a package costs about 40 MiB of traffic
instead of 8 GiB.

Every blob is checked against the SHA-256 the manifest carries for it, and
the finished image against the partition's own SHA-256, before the image is
written to the output path.

Usage:
    ota-recovery.py --ota PATH_OR_HTTPS_URL --out recovery.img
                    [--expect-sha256 HEX]

The image's SHA-256 is printed on stdout; a failure is reported on stderr
with exit status 1.
"""

import argparse
import bz2
import hashlib
import lzma
import os
import struct
import sys
import time
import urllib.request

BLOCK = 4096


class Reader:
    """Fixed-width reads at an offset, from a local file or an HTTP URL."""

    def __init__(self, source):
        self.source = source
        self.url = source.startswith(("http://", "https://"))
        if self.url:
            self.size = self._probe_size()
        else:
            self.size = os.path.getsize(source)
            self.file = open(source, "rb")

    def _probe_size(self):
        request = urllib.request.Request(self.source, method="HEAD")
        with urllib.request.urlopen(request, timeout=60) as answer:
            length = answer.headers.get("Content-Length")
            if length is None:
                raise SystemExit("%s answers no Content-Length" % self.source)
            return int(length)

    def read(self, offset, length):
        if offset < 0 or length < 0 or offset + length > self.size:
            raise SystemExit("a read of %d bytes at %d runs past %d" % (length, offset, self.size))
        if not self.url:
            self.file.seek(offset)
            data = self.file.read(length)
            if len(data) != length:
                raise SystemExit("a short read at %d" % offset)
            return data
        for attempt in range(5):
            try:
                request = urllib.request.Request(self.source, headers={"Range": "bytes=%d-%d" % (offset, offset + length - 1)})
                with urllib.request.urlopen(request, timeout=120) as answer:
                    status = answer.getcode()
                    data = answer.read()
                if status != 206:
                    if len(data) == self.size:
                        return data[offset : offset + length]
                    raise SystemExit("%s did not answer a range request (HTTP %s)" % (self.source, status))
                if len(data) != length:
                    raise SystemExit("a short range read at %d: %d of %d" % (offset, len(data), length))
                return data
            except SystemExit:
                raise
            except Exception as error:  # retried, then reported
                if attempt == 4:
                    raise SystemExit("reading %s at %d failed: %s" % (self.source, offset, error))
                time.sleep(1 + attempt)


# --- the zip ---------------------------------------------------------------

EOCD = 0x06054B50
EOCD64 = 0x06064B50
LOCATOR64 = 0x07064B50
CENTRAL = 0x02014B50
LOCAL = 0x04034B50


def u16(data, at):
    return struct.unpack_from("<H", data, at)[0]


def u32(data, at):
    return struct.unpack_from("<I", data, at)[0]


def u64(data, at):
    return struct.unpack_from("<Q", data, at)[0]


def central_directory(reader):
    tail = min(reader.size, 22 + 0xFFFF + 20)
    end = reader.read(reader.size - tail, tail)
    at = end.rfind(struct.pack("<I", EOCD))
    if at < 0:
        raise SystemExit("%s holds no zip end record" % reader.source)
    cd_size = u32(end, at + 12)
    cd_offset = u32(end, at + 16)
    entries = u16(end, at + 10)
    if cd_offset == 0xFFFFFFFF or cd_size == 0xFFFFFFFF or entries == 0xFFFF:
        locator = end.rfind(struct.pack("<I", LOCATOR64), 0, at)
        if locator < 0:
            raise SystemExit("%s says zip64 but holds no zip64 locator" % reader.source)
        record = reader.read(u64(end, locator + 8), 56)
        if u32(record, 0) != EOCD64:
            raise SystemExit("%s has no zip64 end record where it says" % reader.source)
        cd_size = u64(record, 40)
        cd_offset = u64(record, 48)
    return reader.read(cd_offset, cd_size)


def entry(central, name):
    """The central directory's record of `name`: where its data is, and its
    sizes, with zip64's values put back where the 32-bit fields stood in."""
    at = 0
    while at + 46 <= len(central):
        if u32(central, at) != CENTRAL:
            break
        plain = u32(central, at + 24)
        compressed = u32(central, at + 20)
        name_len = u16(central, at + 28)
        extra_len = u16(central, at + 30)
        comment_len = u16(central, at + 32)
        local = u32(central, at + 42)
        held = central[at + 46 : at + 46 + name_len].decode("utf-8", "replace")
        extra = central[at + 46 + name_len : at + 46 + name_len + extra_len]
        if held == name:
            at2 = 0
            while at2 + 4 <= len(extra):
                tag = u16(extra, at2)
                size = u16(extra, at2 + 2)
                if tag == 0x0001:
                    values = extra[at2 + 4 : at2 + 4 + size]
                    cursor = 0
                    if plain == 0xFFFFFFFF:
                        plain = u64(values, cursor)
                        cursor += 8
                    if compressed == 0xFFFFFFFF:
                        compressed = u64(values, cursor)
                        cursor += 8
                    if local == 0xFFFFFFFF:
                        local = u64(values, cursor)
                at2 += 4 + size
            return {"offset": local, "compressed": compressed, "plain": plain}
        at += 46 + name_len + extra_len + comment_len
    return None


def local_header(reader, offset):
    header = reader.read(offset, 30)
    if u32(header, 0) != LOCAL:
        raise SystemExit("no local header at %d" % offset)
    return u16(header, 26), u16(header, 28)


# --- the payload -------------------------------------------------------------

NAMES = {0: "REPLACE", 1: "REPLACE_BZ", 8: "REPLACE_XZ"}


def varint(data, at):
    value = 0
    shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if not byte & 0x80:
            return value & 0xFFFFFFFFFFFFFFFF, at


def fields(data):
    at = 0
    out = []
    while at < len(data):
        key, at = varint(data, at)
        field, wire = key >> 3, key & 7
        if wire == 0:
            value, at = varint(data, at)
        elif wire == 1:
            value = data[at : at + 8]
            at += 8
        elif wire == 2:
            size, at = varint(data, at)
            value = data[at : at + size]
            at += size
        elif wire == 5:
            value = data[at : at + 4]
            at += 4
        else:
            raise SystemExit("a protobuf field of wire type %d" % wire)
        out.append((field, wire, value))
    return out


def one(fields_, number, default=None):
    for field, wire, value in fields_:
        if field == number:
            return value
    return default


def payload(reader, offset):
    header = reader.read(offset, 24)
    if header[:4] != b"CrAU":
        raise SystemExit("%s holds no payload where its zip says" % reader.source)
    # The payload's own header is big-endian, where the zip's records are
    # little-endian.
    version = struct.unpack_from(">Q", header, 4)[0]
    manifest_size = struct.unpack_from(">Q", header, 12)[0]
    signature = struct.unpack_from(">I", header, 20)[0] if version >= 2 else 0
    manifest = reader.read(offset + 24, manifest_size)
    return manifest, offset + 24 + manifest_size + signature


def recovery(manifest):
    for part in [value for field, wire, value in fields(manifest) if field == 13]:
        held = fields(part)
        if one(held, 1) != b"recovery":
            continue
        info = fields(one(held, 7))
        ops = []
        for field, wire, value in held:
            if field != 8:
                continue
            op = fields(value)
            blocks = []
            start = 0
            for sub_field, sub_wire, sub in fields(one(op, 6, b"")):
                if sub_field == 1:
                    start = sub
                elif sub_field == 2:
                    blocks.append((start, sub))
            ops.append({
                "type": one(op, 1),
                "offset": one(op, 2, 0),
                "length": one(op, 3, 0),
                "blocks": blocks,
                "hash": one(op, 8),
            })
        return {"size": one(info, 1), "hash": one(info, 2), "ops": ops}
    raise SystemExit("the payload updates no recovery partition")


def main():
    parser = argparse.ArgumentParser(description="Take the recovery partition out of an Android A/B OTA package.")
    parser.add_argument("--ota", required=True, help="the OTA zip: a path or an https URL")
    parser.add_argument("--out", required=True, help="where to write the recovery image")
    parser.add_argument("--expect-sha256", default=None, help="the SHA-256 the image must have")
    parser.add_argument("--quiet", action="store_true", help="no progress on stderr")
    args = parser.parse_args()

    reader = Reader(args.ota)
    central = central_directory(reader)
    held = entry(central, "payload.bin")
    if held is None:
        raise SystemExit("%s holds no payload.bin" % args.ota)
    name_len, extra_len = local_header(reader, held["offset"])
    data = held["offset"] + 30 + name_len + extra_len
    manifest, blobs = payload(reader, data)
    part = recovery(manifest)
    if not part["size"]:
        raise SystemExit("the manifest gives the recovery partition no size")
    if not args.quiet:
        print("recovery: %d bytes, %d operations" % (part["size"], len(part["ops"])), file=sys.stderr)

    image = bytearray(part["size"])
    for index, op in enumerate(part["ops"], 1):
        if op["type"] == 6:
            continue
        if op["type"] not in NAMES:
            raise SystemExit("operation %d is type %d, which this script does not handle" % (index, op["type"]))
        blob = reader.read(blobs + op["offset"], op["length"])
        if op["hash"] is not None and hashlib.sha256(blob).digest() != op["hash"]:
            raise SystemExit("operation %d's data does not hash to what the manifest says" % index)
        raw = blob if op["type"] == 0 else (bz2.decompress(blob) if op["type"] == 1 else lzma.decompress(blob))
        at = 0
        for start, count in op["blocks"]:
            size = count * BLOCK
            if start * BLOCK + size > len(image):
                raise SystemExit("operation %d writes past the partition" % index)
            image[start * BLOCK : start * BLOCK + size] = raw[at : at + size]
            at += size
        if at != len(raw):
            raise SystemExit("operation %d's data does not fill its blocks" % index)
        if not args.quiet and (index % 10 == 0 or index == len(part["ops"])):
            print("  %d/%d" % (index, len(part["ops"])), file=sys.stderr)

    digest = hashlib.sha256(image).hexdigest()
    if part["hash"] is not None and digest != part["hash"].hex():
        raise SystemExit("the image hashes to %s, not the %s the manifest says" % (digest, part["hash"].hex()))
    if args.expect_sha256 and digest != args.expect_sha256.lower():
        raise SystemExit("the image hashes to %s, not the %s expected" % (digest, args.expect_sha256))
    with open(args.out, "wb") as out:
        out.write(image)
    print(digest)


if __name__ == "__main__":
    main()
