/* esp-proto.js — ESP32 ROM 串口协议引擎 + 各系列知识库
 * 纯数据/纯函数，无 DOM 依赖：浏览器用 <script src> 全局 EspProto，Node 直接 require 做单元测试。
 *
 * 协议常量逐条核对自 esptool 源码（esp-idf v6.1.1 的 esptool loader.py），非凭记忆：
 *   - 帧结构 struct.pack(b"<BBHI", 0x00, op, len(data), chk) + data   (loader.py:594)
 *   - ESP_CHECKSUM_MAGIC = 0xEF，checksum = 逐字节 XOR                (loader.py:564-567)
 *   - SLIP：包界 0xC0；转义 0xDB->0xDB 0xDD，0xC0->0xDB 0xDC          (loader.py:541-545)
 *   - ESP_CMDS 命令码表                                             (loader.py:289-336)
 *   - FLASH_WRITE_SIZE = 0x400, ESP_RAM_BLOCK = 0x1800
 * 芯片 IMAGE_CHIP_ID 来自 esptool/targets/*.py（esp32=0, c3=5, s3=9, c6=13）。
 */
(function (root, factory) {
  var lib = factory();
  if (typeof module !== "undefined" && module.exports) module.exports = lib;
  if (root) root.EspProto = lib;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  // ---- SLIP ----
  var SLIP = { END: 0xc0, ESC: 0xdb, ESC_END: 0xdc, ESC_ESC: 0xdd };

  // 单个 payload -> 一个完整 SLIP 帧（首尾各 0xC0，内部转义）
  function slipEncode(payload) {
    var out = [SLIP.END];
    for (var i = 0; i < payload.length; i++) {
      var b = payload[i];
      if (b === SLIP.ESC) out.push(SLIP.ESC, SLIP.ESC_ESC);
      else if (b === SLIP.END) out.push(SLIP.ESC, SLIP.ESC_END);
      else out.push(b);
    }
    out.push(SLIP.END);
    return Uint8Array.from(out);
  }

  // 从字节流里切出所有 SLIP 帧（剥离 0xC0、反转义）。残留的不完整尾巴丢弃。
  function slipDecode(bytes) {
    var frames = [];
    var cur = [];
    var esc = false;
    for (var i = 0; i < bytes.length; i++) {
      var b = bytes[i];
      if (b === SLIP.END) {
        if (cur.length) frames.push(Uint8Array.from(cur));
        cur = [];
        esc = false;
        continue;
      }
      if (esc) {
        if (b === SLIP.ESC_ESC) cur.push(SLIP.ESC);
        else if (b === SLIP.ESC_END) cur.push(SLIP.END);
        else cur.push(b); // 容错：非法转义按字面保留
        esc = false;
      } else if (b === SLIP.ESC) {
        esc = true;
      } else {
        cur.push(b);
      }
    }
    return frames;
  }

  // ---- ROM 命令 ----
  var CMD = {
    FLASH_BEGIN: 0x02,
    FLASH_DATA: 0x03,
    FLASH_END: 0x04,
    MEM_BEGIN: 0x05,
    MEM_END: 0x06,
    MEM_DATA: 0x07,
    SYNC: 0x08,
    WRITE_REG: 0x09,
    READ_REG: 0x0a,
    SPI_SET_PARAMS: 0x0b,
    SPI_ATTACH: 0x0d,
    READ_FLASH_SLOW: 0x0e,
    CHANGE_BAUDRATE: 0x0f,
    FLASH_DEFL_BEGIN: 0x10,
    FLASH_DEFL_DATA: 0x11,
    FLASH_DEFL_END: 0x12,
    SPI_FLASH_MD5: 0x13,
    GET_SECURITY_INFO: 0x14,
    ERASE_FLASH: 0xd0,
    ERASE_REGION: 0xd1,
    READ_FLASH: 0xd2,
    RUN_USER_CODE: 0xd3,
    ROM_INVALID_RECV_MSG: 0x05,
  };

  var CHECKSUM_MAGIC = 0xef;
  var FLASH_WRITE_SIZE = 0x400; // 1024B，未压缩写入块
  var ESP_RAM_BLOCK = 0x1800;

  function checksum(data, state) {
    if (state === undefined) state = CHECKSUM_MAGIC;
    for (var i = 0; i < data.length; i++) state ^= data[i];
    return state >>> 0;
  }

  // 构造一个 ROM 命令裸帧（未 SLIP 编码）。
  // op: 命令码; data: Uint8Array; wantChk: true 时按 XOR 算校验，否则 0（读类命令）
  function buildCommand(op, data, wantChk) {
    data = data || new Uint8Array(0);
    var chk = wantChk ? checksum(data) : 0;
    var frame = new Uint8Array(8 + data.length);
    var dv = new DataView(frame.buffer);
    dv.setUint8(0, 0x00); // direction: 请求
    dv.setUint8(1, op);
    dv.setUint16(2, data.length, true);
    dv.setUint32(4, chk >>> 0, true);
    frame.set(data, 8);
    return frame;
  }

  // SYNC payload：0x07 0x07 0x12 0x20 + 32×0x55（esptool 标准握手）
  function syncPayload() {
    var p = new Uint8Array(36);
    p[0] = 0x07; p[1] = 0x07; p[2] = 0x12; p[3] = 0x20;
    for (var i = 4; i < 36; i++) p[i] = 0x55;
    return p;
  }

  // 解析 ROM 响应裸帧 -> {op, value, status, data}
  function parseResponse(frame) {
    if (!frame || frame.length < 8) return null;
    var dv = new DataView(frame.buffer, frame.byteOffset, frame.byteLength);
    var dir = dv.getUint8(0);
    var op = dv.getUint8(1);
    var len = dv.getUint16(2, true);
    var value = dv.getUint32(4, true);
    var data = frame.slice(8, 8 + len);
    return { dir: dir, op: op, len: len, value: value, data: data };
  }

  // ---- 芯片识别（IMAGE_CHIP_ID，esptool targets 权威值）----
  var CHIP_BY_ID = {
    0: { key: "esp32", name: "ESP32", arch: "Xtensa 双核 LX6", id: 0 },
    5: { key: "esp32c3", name: "ESP32-C3", arch: "RISC-V 单核", id: 5 },
    9: { key: "esp32s3", name: "ESP32-S3", arch: "Xtensa 双核 LX7", id: 9 },
    13: { key: "esp32c6", name: "ESP32-C6", arch: "RISC-V 单核", id: 13 },
  };

  function chipFromImageId(id) {
    return CHIP_BY_ID[id] || null;
  }

  // ---- ESP-IDF 分区表解析 ----
  // 每条目 32B：magic u16(0x50AA) | type u8 | subtype u8 | offset u32 | size u32 | label[16] | flags u32
  var PART_MAGIC = 0x50aa;
  function parsePartitionTable(bytes, baseAddr) {
    baseAddr = baseAddr === undefined ? 0x8000 : baseAddr;
    var entries = [];
    var dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    for (var off = 0; off + 32 <= bytes.length; off += 32) {
      var magic = dv.getUint16(off, true);
      if (magic === 0xffff || magic === 0x0000) break;
      if (magic !== PART_MAGIC) continue;
      var type = dv.getUint8(off + 2);
      var subtype = dv.getUint8(off + 3);
      var poff = dv.getUint32(off + 4, true);
      var size = dv.getUint32(off + 8, true);
      var labelBytes = bytes.slice(off + 12, off + 28);
      var label = "";
      for (var i = 0; i < labelBytes.length; i++) {
        var lb = labelBytes[i];
        if (lb === 0x00 || lb === 0xff) break; // null 结尾或擦除填充值即停
        label += String.fromCharCode(lb);
      }
      var flags = dv.getUint32(off + 28, true);
      entries.push({
        label: label,
        type: type,
        subtype: subtype,
        typeLabel: partTypeLabel(type, subtype),
        offset: poff,
        size: size,
        flags: flags,
      });
    }
    return { base: baseAddr, entries: entries };
  }

  function partTypeLabel(type, subtype) {
    if (type === 0) {
      var appSub = { 0: "factory", 0x10: "ota_0", 0x11: "ota_1", 0x20: "test" };
      return "app/" + (appSub[subtype] || "0x" + subtype.toString(16));
    }
    if (type === 1) {
      var dataSub = { 0: "ota", 1: "phy", 2: "nvs", 3: "coredump", 4: "nvs_keys", 5: "efuse", 6: "undefined", 0x80: "esphttpd", 0x81: "fat", 0x82: "spiffs", 0x83: "littlefs" };
      return "data/" + (dataSub[subtype] || "0x" + subtype.toString(16));
    }
    return "0x" + type.toString(16) + "/0x" + subtype.toString(16);
  }

  // ---- MD5（纯 JS，RFC1321）----
  function md5(bytes) {
    function add32(a, b) { return (a + b) & 0xffffffff; }
    function rol(n, c) { return (n << c) | (n >>> (32 - c)); }
    function cmn(q, a, b, x, s, t) { return add32(rol(add32(add32(a, q), add32(x, t)), s), b); }
    function ff(a, b, c, d, x, s, t) { return cmn((b & c) | (~b & d), a, b, x, s, t); }
    function gg(a, b, c, d, x, s, t) { return cmn((b & d) | (c & ~d), a, b, x, s, t); }
    function hh(a, b, c, d, x, s, t) { return cmn(b ^ c ^ d, a, b, x, s, t); }
    function ii(a, b, c, d, x, s, t) { return cmn(c ^ (b | ~d), a, b, x, s, t); }

    var n = bytes.length;
    var words = [];
    for (var i = 0; i < n; i++) words[i >> 2] = (words[i >> 2] || 0) | (bytes[i] << ((i % 4) * 8));
    words[n >> 2] = (words[n >> 2] || 0) | (0x80 << ((n % 4) * 8));
    var bitLen = n * 8;
    var total = (((n + 8) >> 6) + 1) << 4;
    words[total - 2] = bitLen & 0xffffffff;
    words[total - 1] = Math.floor(bitLen / 0x100000000) & 0xffffffff;

    var a = 0x67452301, b = 0xefcdab89, c = 0x98badcfe, d = 0x10325476;
    for (var j = 0; j < words.length; j += 16) {
      var oa = a, ob = b, oc = c, od = d;
      var w = function (k) { return words[j + k] | 0; };
      a = ff(a, b, c, d, w(0), 7, 0xd76aa478); d = ff(d, a, b, c, w(1), 12, 0xe8c7b756);
      c = ff(c, d, a, b, w(2), 17, 0x242070db); b = ff(b, c, d, a, w(3), 22, 0xc1bdceee);
      a = ff(a, b, c, d, w(4), 7, 0xf57c0faf); d = ff(d, a, b, c, w(5), 12, 0x4787c62a);
      c = ff(c, d, a, b, w(6), 17, 0xa8304613); b = ff(b, c, d, a, w(7), 22, 0xfd469501);
      a = ff(a, b, c, d, w(8), 7, 0x698098d8); d = ff(d, a, b, c, w(9), 12, 0x8b44f7af);
      c = ff(c, d, a, b, w(10), 17, 0xffff5bb1); b = ff(b, c, d, a, w(11), 22, 0x895cd7be);
      a = ff(a, b, c, d, w(12), 7, 0x6b901122); d = ff(d, a, b, c, w(13), 12, 0xfd987193);
      c = ff(c, d, a, b, w(14), 17, 0xa679438e); b = ff(b, c, d, a, w(15), 22, 0x49b40821);
      a = gg(a, b, c, d, w(1), 5, 0xf61e2562); d = gg(d, a, b, c, w(6), 9, 0xc040b340);
      c = gg(c, d, a, b, w(11), 14, 0x265e5a51); b = gg(b, c, d, a, w(0), 20, 0xe9b6c7aa);
      a = gg(a, b, c, d, w(5), 5, 0xd62f105d); d = gg(d, a, b, c, w(10), 9, 0x02441453);
      c = gg(c, d, a, b, w(15), 14, 0xd8a1e681); b = gg(b, c, d, a, w(4), 20, 0xe7d3fbc8);
      a = gg(a, b, c, d, w(9), 5, 0x21e1cde6); d = gg(d, a, b, c, w(14), 9, 0xc33707d6);
      c = gg(c, d, a, b, w(3), 14, 0xf4d50d87); b = gg(b, c, d, a, w(8), 20, 0x455a14ed);
      a = gg(a, b, c, d, w(13), 5, 0xa9e3e905); d = gg(d, a, b, c, w(2), 9, 0xfcefa3f8);
      c = gg(c, d, a, b, w(7), 14, 0x676f02d9); b = gg(b, c, d, a, w(12), 20, 0x8d2a4c8a);
      a = hh(a, b, c, d, w(5), 4, 0xfffa3942); d = hh(d, a, b, c, w(8), 11, 0x8771f681);
      c = hh(c, d, a, b, w(11), 16, 0x6d9d6122); b = hh(b, c, d, a, w(14), 23, 0xfde5380c);
      a = hh(a, b, c, d, w(1), 4, 0xa4beea44); d = hh(d, a, b, c, w(4), 11, 0x4bdecfa9);
      c = hh(c, d, a, b, w(7), 16, 0xf6bb4b60); b = hh(b, c, d, a, w(10), 23, 0xbebfbc70);
      a = hh(a, b, c, d, w(13), 4, 0x289b7ec6); d = hh(d, a, b, c, w(0), 11, 0xeaa127fa);
      c = hh(c, d, a, b, w(3), 16, 0xd4ef3085); b = hh(b, c, d, a, w(6), 23, 0x04881d05);
      a = hh(a, b, c, d, w(9), 4, 0xd9d4d039); d = hh(d, a, b, c, w(12), 11, 0xe6db99e5);
      c = hh(c, d, a, b, w(15), 16, 0x1fa27cf8); b = hh(b, c, d, a, w(2), 23, 0xc4ac5665);
      a = ii(a, b, c, d, w(0), 6, 0xf4292244); d = ii(d, a, b, c, w(7), 10, 0x432aff97);
      c = ii(c, d, a, b, w(14), 15, 0xab9423a7); b = ii(b, c, d, a, w(5), 21, 0xfc93a039);
      a = ii(a, b, c, d, w(12), 6, 0x655b59c3); d = ii(d, a, b, c, w(3), 10, 0x8f0ccc92);
      c = ii(c, d, a, b, w(10), 15, 0xffeff47d); b = ii(b, c, d, a, w(1), 21, 0x85845dd1);
      a = ii(a, b, c, d, w(8), 6, 0x6fa87e4f); d = ii(d, a, b, c, w(15), 10, 0xfe2ce6e0);
      c = ii(c, d, a, b, w(6), 15, 0xa3014314); b = ii(b, c, d, a, w(13), 21, 0x4e0811a1);
      a = ii(a, b, c, d, w(4), 6, 0xf7537e82); d = ii(d, a, b, c, w(11), 10, 0xbd3af235);
      c = ii(c, d, a, b, w(2), 15, 0x2ad7d2bb); b = ii(b, c, d, a, w(9), 21, 0xeb86d391);
      a = add32(a, oa); b = add32(b, ob); c = add32(c, oc); d = add32(d, od);
    }
    function toHex(x) {
      var s = "";
      for (var k = 0; k < 4; k++) s += ("0" + ((x >> (k * 8)) & 0xff).toString(16)).slice(-2);
      return s;
    }
    return toHex(a) + toHex(b) + toHex(c) + toHex(d);
  }

  // ---- 各系列知识库（引脚/特性/JTAG/USB/下载）。数据来源见 README，均为乐鑫官方文档值 ----
  var CHIPS = {
    esp32s3: {
      key: "esp32s3", name: "ESP32-S3", imageId: 9,
      arch: "Xtensa LX7 双核", cpu: "240 MHz", psram: "支持（最大 8MB）",
      wifi: "Wi-Fi 4 (2.4G)", bt: "Bluetooth 5 (LE)",
      usb: "USB-OTG (FS) + USB-Serial-JTAG",
      usbPins: { dp: 20, dn: 19 },
      jtagPins: { tms: 42, tck: 39, tdo: 40, tdi: 41 },
      bootPin: 0, strapping: [0, 3, 45, 46],
      usbSerialJtag: true, hasOtg: true,
      openocd: "esp32s3-builtin.cfg", tapId: "0x120034e5",
    },
    esp32c3: {
      key: "esp32c3", name: "ESP32-C3", imageId: 5,
      arch: "RISC-V 单核 (RV32IMC)", cpu: "160 MHz", psram: "无",
      wifi: "Wi-Fi 4 (2.4G)", bt: "Bluetooth 5 (LE)",
      usb: "USB-Serial-JTAG",
      usbPins: { dp: 19, dn: 18 },
      jtagPins: { tms: 4, tck: 6, tdo: 7, tdi: 5 },
      bootPin: 9, strapping: [2, 8, 9],
      usbSerialJtag: true, hasOtg: false,
      openocd: "esp32c3-builtin.cfg", tapId: null,
    },
    esp32c6: {
      key: "esp32c6", name: "ESP32-C6", imageId: 13,
      arch: "RISC-V 单核", cpu: "160 MHz", psram: "无",
      wifi: "Wi-Fi 6 (2.4G)", bt: "Bluetooth 5 (LE) + 802.15.4",
      usb: "USB-Serial-JTAG",
      usbPins: { dp: 13, dn: 12 },
      jtagPins: { tms: 4, tck: 6, tdo: 7, tdi: 5 },
      bootPin: 9, strapping: [8, 9, 15],
      usbSerialJtag: true, hasOtg: false,
      openocd: "esp32c6-builtin.cfg", tapId: "0x0000dc25",
    },
    esp32: {
      key: "esp32", name: "ESP32", imageId: 0,
      arch: "Xtensa LX6 双核", cpu: "240 MHz", psram: "支持",
      wifi: "Wi-Fi 4 (2.4G)", bt: "Bluetooth 4.2 + BLE",
      usb: "无（需外接 USB-UART 桥）",
      usbPins: null,
      jtagPins: { tms: 14, tck: 13, tdo: 15, tdi: 12 },
      bootPin: 0, strapping: [0, 2, 5, 12, 15],
      usbSerialJtag: false, hasOtg: false,
      openocd: "esp32.cfg", tapId: null,
    },
  };

  return {
    SLIP: SLIP,
    slipEncode: slipEncode,
    slipDecode: slipDecode,
    CMD: CMD,
    CHECKSUM_MAGIC: CHECKSUM_MAGIC,
    FLASH_WRITE_SIZE: FLASH_WRITE_SIZE,
    ESP_RAM_BLOCK: ESP_RAM_BLOCK,
    checksum: checksum,
    buildCommand: buildCommand,
    syncPayload: syncPayload,
    parseResponse: parseResponse,
    CHIP_BY_ID: CHIP_BY_ID,
    chipFromImageId: chipFromImageId,
    parsePartitionTable: parsePartitionTable,
    partTypeLabel: partTypeLabel,
    md5: md5,
    CHIPS: CHIPS,
  };
});
