"""Rebuild the original Hall module bundled with the launcher using Zig and NDK lld."""
from pathlib import Path
import argparse, os, re, subprocess, tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]

def check(ok, message):
    if not ok:
        raise ValueError(message)

def compile_hall(ndk, tmp):
    # Keep the Rust catalog as the single source of quest IDs and targets.
    source = (ROOT/'crates/mhp3rd-launcher/src/guild.rs').read_text()
    groups = source.split('const BOARD:', 1)[1].split('\n];', 1)[0].split('&[')[-3:]
    rows = [re.findall(r'job\((\d+), "[^"]+", (\d+), (\d+)\)', group) for group in groups]
    counts = list(map(len, rows))
    check(counts == [7,7,8], "Unexpected G-Rank catalog")
    header = 'static const u8 counts[]={7,7,8};\nstatic const struct Job board[3][8]={\n'
    for row in rows:
        header += '{' + ','.join('{%s,{%s,%s}}' % job for job in row) + '},\n'
    (tmp/'board.h').write_text(header+'};\n')
    (tmp/'hall.ld').write_text("""
    SECTIONS {
      . = 0x08801000;
      .status : { *(.status) }
      . = 0x08801010;
      .display : { *(.display) }
      .text : { *(.text*) }
      .rodata : { *(.rodata*) }
      .data : { *(.data*) *(.got*) }
      .bss : { *(.bss*) }
      ASSERT(. <= 0x08803e00, "Hall data too large")
      . = 0x08803e00;
      .pad : { *(.pad) }
      ASSERT(. <= 0x08804000, "Hall module too large")
      /DISCARD/ : { *(.MIPS.abiflags) *(.reginfo) *(.comment) *(.note*) }
    }""")
    tools = next((ndk/'toolchains/llvm/prebuilt').glob('*/bin/clang.exe')).parent
    subprocess.run([ROOT/'target/grank-toolchain/ziglang/zig.exe','cc','-target','mipsel-freestanding','-mcpu=mips2','-fno-stack-protector',
                    '-msoft-float','-G0','-mno-abicalls','-fno-pic','-ffreestanding','-Oz','-Wall','-Werror',
                    '-I',tmp,'-c',HERE/'hall.c','-o',tmp/'hall.o'],check=True)
    subprocess.run([tools/'ld.lld.exe','-T',tmp/'hall.ld','--oformat=binary',
                    tmp/'hall.o','-o',tmp/'hall.bin'],check=True)
    code=(tmp/'hall.bin').read_bytes()
    check(code[:4]==b'URG1' and len(code)<=0x3000, "Invalid Hall module")
    return code.ljust(0x3000,b'\0')

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--ndk',type=Path,default=Path(os.environ['LOCALAPPDATA'])/'Android/Sdk/ndk/27.1.12297006')
    args=parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        (HERE/'hall.dat').write_bytes(compile_hall(args.ndk,Path(tmp)).rstrip(bytes(1)))
