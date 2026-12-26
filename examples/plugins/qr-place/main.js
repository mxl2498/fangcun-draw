// QR version 1, byte mode, level L, mask 0. A single block of 19 + 7 bytes.
function matrix(text) {
  const bytes = [0x40 | (text.length >> 4)];
  let carry = text.length << 4;
  for (const ch of text) {
    const b = ch.charCodeAt(0);
    bytes.push((carry & 240) | (b >> 4));
    carry = b << 4;
  }
  bytes.push(carry & 240);
  for (let pad = 0; bytes.length < 19; pad++) bytes.push(pad % 2 ? 17 : 236);
  function multiply(a, b) {
    let v = 0;
    while (b) {
      if (b & 1) v ^= a;
      b >>= 1;
      a = (a << 1) ^ (a & 128 ? 0x11d : 0);
    }
    return v;
  }
  const generator = [127, 122, 154, 164, 11, 68, 117];
  const parity = Array(7).fill(0);
  for (const b of bytes) {
    const lead = b ^ parity.shift();
    parity.push(0);
    generator.forEach((g, i) => parity[i] ^= multiply(lead, g));
  }
  bytes.push(...parity);
  const a = Array.from({length:21}, () => Array(21).fill(null));
  for (const [x,y] of [[3,3],[17,3],[3,17]]) {
    for (let r = -4; r <= 4; r++) for (let c = -4; c <= 4; c++) {
      const d = Math.max(Math.abs(r), Math.abs(c));
      if (a[y+r] && x+c >= 0 && x+c < 21) a[y+r][x+c] = d !== 2 && d !== 4;
    }
  }
  for (let i = 8; i < 13; i++) a[6][i] = a[i][6] = i % 2 === 0;
  for (let i = 0; i < 15; i++) {
    const bit = !!(0x77c4 & (1 << i));
    if (i < 8) a[i < 6 ? i : i+1][8] = a[8][20-i] = bit;
    else a[8][i === 8 ? 7 : 14-i] = a[i+6][8] = bit;
  }
  a[13][8] = true;
  let n = 0, up = true;
  for (let right = 20; right > 0; right -= 2) {
    if (right === 6) right--;
    for (let j = 0; j < 21; j++) {
      const y = up ? 20-j : j;
      for (const x of [right, right-1]) if (a[y][x] === null) {
        const bit = !!(bytes[n >> 3] & (128 >> (n % 8)));
        a[y][x] = bit !== ((x+y) % 2 === 0);
        n++;
      }
    }
    up = !up;
  }
  return a;
}

const TraceDrawPlugin = {
  name: 'qr-place', version: '1.0.0',
  run() {
    const text = prompt('QR text (1-17 printable ASCII characters)', '');
    if (!text) return;
    if (!/^[ -~]{1,17}$/.test(text)) return print('Use 1-17 printable ASCII characters.');
    const rows = matrix(text);
    const ids = [];
    function box(x, y, w, h, value) {
      const shape = ActiveLayer.CreateRectangle(x,y,w,h);
      shape.Outline.SetNoOutline();
      shape.Fill.ApplyUniformFill(Color.RGB(value,value,value));
      ids.push(shape.id);
    }
    box(10,10,29,29,255);
    rows.forEach((row, y) => {
      for (let x = 0; x < 21;) {
        if (!row[x]) { x++; continue; }
        const start = x;
        while (row[x]) x++;
        box(14+start,34-y,x-start,1,0);
      }
    });
    new ShapeRange(ids).Group().CreateSelection();
  }
};
