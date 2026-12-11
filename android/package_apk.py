"""Package the Rust NativeActivity, Android bridge and compiled resources."""
from pathlib import Path
import shutil, struct, sys, zipfile

resources, dex, native, output = map(Path, sys.argv[1:])
binary = native.read_bytes()
assert binary[:5] == b"\x7fELF\x02", "Expected a 64-bit ELF shared library"
assert struct.unpack_from("<H", binary, 18)[0] == 183, "Expected ARM64"
program_offset = struct.unpack_from("<Q", binary, 32)[0]
entry_size, count = struct.unpack_from("<HH", binary, 54)
for index in range(count):
    offset = program_offset + entry_size * index
    if struct.unpack_from("<I", binary, offset)[0] == 1:
        assert struct.unpack_from("<Q", binary, offset + 48)[0] >= 16384, "ELF is not 16K page compatible"
shutil.copyfile(resources, output)
with zipfile.ZipFile(output, "a", zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
    archive.write(dex, "classes.dex")
    archive.write(native, "lib/arm64-v8a/libdazzcam.so")
with zipfile.ZipFile(output) as archive:
    assert archive.testzip() is None
    assert {"classes.dex", "AndroidManifest.xml", "lib/arm64-v8a/libdazzcam.so"} <= set(archive.namelist())
print(f"Packaged {output.stat().st_size:,} bytes")
