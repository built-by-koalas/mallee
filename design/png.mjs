import {crc32, deflateSync} from 'node:zlib';

function uint(n) {
  const buf = Buffer.alloc(4);
  buf.writeUInt32BE(n);
  return buf;
}
function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), data]);
  return Buffer.concat([uint(data.length), body, uint(crc32(body))]);
}

// Filter 0, then RGB or RGBA on each row. Empty pixels stay transparent.
export function png(width, height, pixel, background) {
  const stride = background ? 3 : 4;
  const raw = Buffer.alloc(height * (1 + width * stride));
  let at = 0;
  for (let y = 0; y < height; y++) {
    at++;
    for (let x = 0; x < width; x++, at += stride) {
      const ink = pixel(x, y) ?? background;
      if (!ink) continue;
      raw.set(ink, at);
      if (!background) raw[at+3] = 255;
    }
  }
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a','hex'),
    chunk('IHDR', Buffer.concat([uint(width), uint(height), Buffer.from([8,background ? 2 : 6,0,0,0])])),
    chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))
  ]);
}
