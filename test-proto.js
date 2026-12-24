// test-proto.js — esp-proto.js 的单元测试（Node 跑：node test-proto.js）
var P = require("./esp-proto.js");
var assert = require("assert");
var pass = 0, fail = 0;
function ok(name, fn) {
  try { fn(); pass++; console.log("  ✓ " + name); }
  catch (e) { fail++; console.log("  ✗ " + name + "  →  " + e.message); }
}

console.log("SLIP 编解码");
ok("转义 0xC0 / 0xDB 并首尾封帧", function () {
  var payload = Uint8Array.from([0x08, 0xc0, 0xdb, 0x55, 0x00]);
  var enc = P.slipEncode(payload);
  assert.strictEqual(enc[0], 0xc0);
  assert.strictEqual(enc[enc.length - 1], 0xc0);
  // 0xC0 -> 0xDB 0xDC ; 0xDB -> 0xDB 0xDD
  var frames = P.slipDecode(enc);
  assert.strictEqual(frames.length, 1);
  assert.deepStrictEqual(Array.from(frames[0]), Array.from(payload));
});
ok("多帧切分 + 保留 0 字节", function () {
  var a = P.slipEncode(Uint8Array.from([1, 2, 3]));
  var b = P.slipEncode(Uint8Array.from([0x00, 0xc0]));
  var stream = new Uint8Array(a.length + b.length);
  stream.set(a, 0); stream.set(b, a.length);
  var frames = P.slipDecode(stream);
  assert.strictEqual(frames.length, 2);
  assert.deepStrictEqual(Array.from(frames[1]), [0x00, 0xc0]);
});
ok("非法转义按字面容错", function () {
  var frames = P.slipDecode(Uint8Array.from([0xc0, 0xdb, 0x99, 0xc0]));
  assert.deepStrictEqual(Array.from(frames[0]), [0x99]);
});

console.log("checksum（XOR 0xEF）");
ok("空数据 = 0xEF", function () {
  assert.strictEqual(P.checksum(new Uint8Array(0)), 0xef);
});
ok("单字节 XOR", function () {
  assert.strictEqual(P.checksum(Uint8Array.from([0x01])), 0xee);
});
ok("多字节逐个 XOR", function () {
  assert.strictEqual(P.checksum(Uint8Array.from([0xff, 0x0f])), 0xef ^ 0xff ^ 0x0f);
});

console.log("ROM 命令帧结构 <BBHI>");
ok("帧头字段（dir/op/len/chk）字节级正确", function () {
  var data = Uint8Array.from([0x11, 0x22]);
  var f = P.buildCommand(P.CMD.READ_REG, data, true); // READ_REG 校验按数据算（此处验证结构）
  var dv = new DataView(f.buffer);
  assert.strictEqual(dv.getUint8(0), 0x00, "direction=0x00");
  assert.strictEqual(dv.getUint8(1), P.CMD.READ_REG);
  assert.strictEqual(dv.getUint16(2, true), 2, "len=2");
  assert.strictEqual(dv.getUint32(4, true), P.checksum(data), "chk=XOR");
  assert.deepStrictEqual(Array.from(f.slice(8)), [0x11, 0x22], "payload 附后");
  assert.strictEqual(f.length, 8 + 2);
});
ok("wantChk=false 时校验为 0", function () {
  var f = P.buildCommand(P.CMD.SYNC, new Uint8Array(0), false);
  var dv = new DataView(f.buffer);
  assert.strictEqual(dv.getUint32(4, true), 0);
});

console.log("响应解析");
ok("parseResponse 还原 value/data", function () {
  var raw = new Uint8Array(8 + 2);
  var dv = new DataView(raw.buffer);
  dv.setUint8(0, 0x01); dv.setUint8(1, 0x0a);
  dv.setUint16(2, 2, true); dv.setUint32(4, 0x12345678, true);
  raw[8] = 0xaa; raw[9] = 0xbb;
  var r = P.parseResponse(raw);
  assert.strictEqual(r.value, 0x12345678);
  assert.deepStrictEqual(Array.from(r.data), [0xaa, 0xbb]);
});

console.log("芯片识别（IMAGE_CHIP_ID）");
ok("0/5/9/13 映射", function () {
  assert.strictEqual(P.chipFromImageId(0).key, "esp32");
  assert.strictEqual(P.chipFromImageId(5).key, "esp32c3");
  assert.strictEqual(P.chipFromImageId(9).key, "esp32s3");
  assert.strictEqual(P.chipFromImageId(13).key, "esp32c6");
});
ok("未知 id 返回 null", function () {
  assert.strictEqual(P.chipFromImageId(99), null);
});

console.log("分区表解析");
ok("构造 8MB 典型分区表并解析", function () {
  // 构造 2 条目 + 结束标记
  var buf = new Uint8Array(32 * 3).fill(0xff);
  var dv = new DataView(buf.buffer);
  function entry(off, label, type, subtype, poff, size) {
    dv.setUint16(off, 0x50aa, true);
    dv.setUint8(off + 2, type); dv.setUint8(off + 3, subtype);
    dv.setUint32(off + 4, poff, true); dv.setUint32(off + 8, size, true);
    for (var i = 0; i < label.length; i++) buf[off + 12 + i] = label.charCodeAt(i);
  }
  entry(0, "nvs", 1, 2, 0x9000, 0x6000);
  entry(32, "factory", 0, 0, 0x20000, 0x1f0000);
  // 第三块留 0xffff 作结束
  var res = P.parsePartitionTable(buf);
  assert.strictEqual(res.entries.length, 2);
  assert.strictEqual(res.entries[0].label, "nvs");
  assert.strictEqual(res.entries[0].typeLabel, "data/nvs");
  assert.strictEqual(res.entries[0].offset, 0x9000);
  assert.strictEqual(res.entries[1].label, "factory");
  assert.strictEqual(res.entries[1].typeLabel, "app/factory");
  assert.strictEqual(res.entries[1].size, 0x1f0000);
});

console.log("MD5（RFC1321 标准向量）");
ok('md5("") = d41d8cd98f00b204e9800998ecf8427e', function () {
  assert.strictEqual(P.md5(new Uint8Array(0)), "d41d8cd98f00b204e9800998ecf8427e");
});
ok('md5("abc") = 900150983cd24fb0d6963f7d28e17f72', function () {
  var s = "abc"; var b = new Uint8Array(s.length);
  for (var i = 0; i < s.length; i++) b[i] = s.charCodeAt(i);
  assert.strictEqual(P.md5(b), "900150983cd24fb0d6963f7d28e17f72");
});

console.log("\n" + (fail === 0 ? "全部通过" : "有失败") + "：pass=" + pass + " fail=" + fail);
process.exit(fail === 0 ? 0 : 1);
