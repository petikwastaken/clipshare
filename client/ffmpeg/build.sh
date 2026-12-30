#!/usr/bin/env bash
# Minimal ffmpeg.exe for the Clipshare client: only what next/daemon/src/transcode.rs, gif.rs and next/ui/src/copy.rs use.
# LGPL (no --enable-gpl): SVT-AV1 and dav1d are BSD, libvpl MIT.
#
# Run in MSYS2 UCRT64 (winget install MSYS2.MSYS2), once:
#   pacman -S --needed make diffutils mingw-w64-ucrt-x86_64-{gcc,nasm,pkgconf,svt-av1,dav1d,ffnvcodec-headers,amf-headers,libvpl}
# then:
#   ./build.sh            -> ../vendor/ffmpeg.exe (next/dist.ps1 takes it from there)
#
# What it can do:
#   in:   mp4/mov, webm/mkv; video H.264, HEVC, VP8, VP9, AV1 (dav1d); audio AAC, Opus (copied, decoders only for probing)
#   out:  mp4 (AV1 + copied audio; H.264 + AAC for a copy to a chat), JPEG frame, raw RGB frames for the GIF, null (encoder probe)
#   AV1:  libsvtav1 (CPU), av1_nvenc, av1_amf, av1_qsv (GPU)
#   H.264: h264_nvenc, h264_amf, h264_qsv (GPU), h264_mf (Windows itself); no x264, that one is GPL
#   misc: scale/fps/format/amix/alimiter filters, lavfi "color" test source, file and pipe protocols
set -euo pipefail

VERSION=9.1
HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$HERE/../vendor/ffmpeg-build"
OUT="$HERE/../vendor"
mkdir -p "$WORK" "$OUT"
cd "$WORK"

if [ ! -d "ffmpeg-$VERSION" ]; then
  curl -fL -o "ffmpeg-$VERSION.tar.xz" "https://ffmpeg.org/releases/ffmpeg-$VERSION.tar.xz"
  tar -xf "ffmpeg-$VERSION.tar.xz"
fi
cd "ffmpeg-$VERSION"

./configure \
  --prefix="$WORK/install" \
  --pkg-config-flags=--static \
  --extra-ldflags=-static --extra-libs=-lstdc++ \
  --disable-everything --disable-autodetect \
  --disable-doc --disable-debug --disable-network --disable-ffplay --disable-ffprobe \
  --disable-shared --enable-static \
  --enable-w32threads \
  --enable-libsvtav1 --enable-libdav1d \
  --enable-ffnvcodec --enable-nvenc --enable-amf --enable-libvpl --enable-mediafoundation \
  --enable-protocol=file,pipe \
  --enable-demuxer=mov,matroska \
  --enable-muxer=mp4,image2,rawvideo,null \
  --enable-decoder=h264,hevc,vp8,vp9,libdav1d,aac,opus,wrapped_avframe \
  --enable-parser=h264,hevc,av1,vp8,vp9,aac,opus \
  --enable-encoder=libsvtav1,av1_nvenc,av1_amf,av1_qsv,h264_nvenc,h264_amf,h264_qsv,h264_mf,aac,mjpeg,rawvideo,wrapped_avframe \
  --enable-bsfs \
  --enable-filter=scale,fps,format,null,anull,aformat,aresample,amix,alimiter,color,setpts,trim \
  --enable-indev=lavfi

make -j"$(nproc)"
strip ffmpeg.exe
cp ffmpeg.exe "$OUT/ffmpeg.exe"

# LGPL: ship the license and say how this binary was made.
cp COPYING.LGPLv2.1 "$OUT/ffmpeg-LICENSE.txt"
{
  echo "ffmpeg $VERSION, LGPL 2.1 or later. Source: https://ffmpeg.org/releases/ffmpeg-$VERSION.tar.xz"
  echo "Built by client/ffmpeg/build.sh in the Clipshare repository with:"
  ./ffmpeg.exe -hide_banner -buildconf 2>&1 | sed -n '/configuration:/,$p'
} > "$OUT/ffmpeg-BUILD.txt"
ls -la "$OUT/ffmpeg.exe"
