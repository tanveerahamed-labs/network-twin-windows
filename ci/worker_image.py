"""Read-only measurements of Windows x64 images. Always pin the whole file."""
import hashlib
import struct
import sys


def require(value, reason):
    if not value:
        raise ValueError(reason)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def fingerprint(path, root):
    raw = path.read_bytes()
    require(len(raw) >= 128 and raw[:2] == b"MZ", "Missing DOS header")
    pe = struct.unpack_from("<I", raw, 60)[0]
    require(64 <= pe <= len(raw) - 264 and raw[pe:pe+4] == b"PE\0\0", "Missing PE header")
    machine, count, timestamp = struct.unpack_from("<HHI", raw, pe+4)
    optional_size = struct.unpack_from("<H", raw, pe+20)[0]
    optional_start = pe+24
    require(machine == 0x8664 and 0 < count <= 96, "Wrong target or section count")
    require(optional_size >= 240 and struct.unpack_from("<H", raw, optional_start)[0] == 0x20b,
            "Expected PE32+")
    table = optional_start + optional_size
    require(table + count*40 <= len(raw), "Short section table")
    checksum_offset = optional_start + 64
    checksum = struct.unpack_from("<I", raw, checksum_offset)[0]
    body = memoryview(raw)
    # This diagnostic partitions the original file. It never patches the image.
    stamps = (pe+8, checksum_offset)
    parts = [body[:stamps[0]], body[stamps[0]+4:stamps[1]], body[stamps[1]+4:]]
    sections = []
    for index in range(count):
        offset = table + 40*index
        name = raw[offset:offset+8].rstrip(b"\0").decode("ascii")
        size, start = struct.unpack_from("<II", raw, offset+16)
        if size:
            require(table + 40*count <= start <= len(raw)-size, "Bad raw section")
        sections.append([name, start, size, sha(body[start:start+size])])
    require(any(s[0] == ".text" and s[2] for s in sections), "Missing code")
    # The PE checksum is a folded word sum with the checksum field omitted, plus file size.
    require(sys.byteorder == "little" and checksum_offset % 2 == 0, "Wrong checksum layout")
    total = sum(body[:len(raw)//2*2].cast("H")) + (raw[-1] if len(raw) % 2 else 0)
    total -= (checksum & 65535) + (checksum >> 16)
    while total >> 16:
        total = (total & 65535) + (total >> 16)
    return dict(raw_sha256=sha(raw), bytes=len(raw), coff_time=timestamp, pe_checksum=checksum,
                checksum_valid=(total + len(raw) == checksum), header_offsets=stamps,
                diagnostic_ranges=[sha(part) for part in parts], sections=sections,
                root_mentions=raw.lower().count(str(root).lower().encode("ascii")))
