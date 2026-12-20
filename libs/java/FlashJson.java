import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.Deflater;
import java.util.zip.Inflater;

public class FlashJson {
    public static void main(String[] args) throws Exception {
        byte[] golden = Files.readAllBytes(Path.of(args.length > 0 ? args[0] : "target/golden.jsonbin"));
        Object decoded = decodeJsonbin(golden);
        if (!(decoded instanceof Map)) throw new AssertionError("map");
        Map<?, ?> map = (Map<?, ?>) decoded;
        if (!Integer.valueOf(1).equals(asInt(map.get("a"))) || !"flashjson_id".equals(map.get("name"))) {
            throw new AssertionError(String.valueOf(decoded));
        }
        List<?> xs = (List<?>) map.get("xs");
        if (xs.size() != 20) throw new AssertionError("xs");
        byte[] packed = encodeJsonbin(parse("{\"name\":\"flashjson_id\",\"n\":3}"), 3);
        Map<?, ?> back = (Map<?, ?>) decodeJsonbin(packed);
        if (!"flashjson_id".equals(back.get("name"))) throw new AssertionError("deflate");
        for (String name : new String[] {"target/golden.zstd.jsonbin", "target/golden.lz4.jsonbin"}) {
            Map<?, ?> codec = (Map<?, ?>) decodeJsonbin(Files.readAllBytes(Path.of(name)));
            if (!"flashjson_id".equals(codec.get("name"))) throw new AssertionError(name);
        }
        System.out.println("java ok");
    }

    static Integer asInt(Object v) {
        if (v instanceof Integer) return (Integer) v;
        if (v instanceof Long) return ((Long) v).intValue();
        return null;
    }

    public static Object parse(String text) {
        Parser p = new Parser(text);
        Object v = p.value();
        p.skip();
        if (p.i < p.s.length()) throw new IllegalArgumentException("余分な入力があります");
        return v;
    }

    static class Parser {
        final String s;
        int i;
        Parser(String s) { this.s = s; }
        void skip() {
            while (true) {
                while (i < s.length() && Character.isWhitespace(s.charAt(i))) i++;
                if (s.startsWith("//", i)) { while (i < s.length() && s.charAt(i) != '\n') i++; continue; }
                if (s.startsWith("/*", i)) {
                    int end = s.indexOf("*/", i + 2);
                    if (end < 0) throw new IllegalArgumentException("コメントが閉じていません");
                    i = end + 2; continue;
                }
                if (i < s.length() && s.charAt(i) == '@') { while (i < s.length() && s.charAt(i) != '\n') i++; continue; }
                break;
            }
        }
        Object value() {
            skip();
            Object v = atom();
            skip();
            while (s.startsWith("??", i)) {
                i += 2;
                Object alt = atom();
                if (v == null) v = alt;
                skip();
            }
            return v;
        }
        Object atom() {
            skip();
            char c = s.charAt(i);
            if (c == '{') return object();
            if (c == '[') return array();
            if (c == '"') return string();
            if (s.startsWith("true", i)) { i += 4; return Boolean.TRUE; }
            if (s.startsWith("false", i)) { i += 5; return Boolean.FALSE; }
            if (s.startsWith("null", i)) { i += 4; return null; }
            if (c == '-' || c == '+' || Character.isDigit(c)) return number();
            throw new IllegalArgumentException("値が読めません");
        }
        Map<String, Object> object() {
            i++;
            Map<String, Object> out = new LinkedHashMap<String, Object>();
            skip();
            if (s.charAt(i) == '}') { i++; return out; }
            while (true) {
                skip();
                String key = s.charAt(i) == '"' ? string() : ident();
                skip();
                if (s.charAt(i) != ':' && s.charAt(i) != '=') throw new IllegalArgumentException("キーの区切りがありません");
                i++;
                out.put(key, value());
                skip();
                if (s.charAt(i) == ',') { i++; skip(); if (s.charAt(i) == '}') { i++; return out; } continue; }
                if (s.charAt(i) == '}') { i++; return out; }
                throw new IllegalArgumentException("オブジェクトが閉じていません");
            }
        }
        List<Object> array() {
            i++;
            List<Object> out = new ArrayList<Object>();
            skip();
            if (s.charAt(i) == ']') { i++; return out; }
            while (true) {
                out.add(value());
                skip();
                if (s.charAt(i) == ',') { i++; skip(); if (s.charAt(i) == ']') { i++; return out; } continue; }
                if (s.charAt(i) == ']') { i++; return out; }
                throw new IllegalArgumentException("配列が閉じていません");
            }
        }
        String string() {
            i++;
            StringBuilder out = new StringBuilder();
            while (i < s.length()) {
                char c = s.charAt(i++);
                if (c == '"') return out.toString();
                if (c == '\\') {
                    char e = s.charAt(i++);
                    out.append(e == 'n' ? '\n' : e == 't' ? '\t' : e);
                } else out.append(c);
            }
            throw new IllegalArgumentException("文字列が閉じていません");
        }
        String ident() {
            int start = i;
            while (i < s.length() && (Character.isLetterOrDigit(s.charAt(i)) || s.charAt(i) == '_')) i++;
            return s.substring(start, i);
        }
        Object number() {
            int start = i;
            if (s.charAt(i) == '-' || s.charAt(i) == '+') i++;
            while (i < s.length() && (Character.isDigit(s.charAt(i)) || s.charAt(i) == '.')) i++;
            String raw = s.substring(start, i);
            if (raw.indexOf('.') >= 0) return Double.valueOf(raw);
            return Integer.valueOf(raw);
        }
    }

    static int code6(int c) {
        if (c >= 'a' && c <= 'z') return c - 'a';
        if (c >= '0' && c <= '9') return 26 + (c - '0');
        if (c == '_') return 36;
        if (c == '-') return 37;
        if (c == '.') return 38;
        if (c >= 'A' && c <= 'Y') return 39 + (c - 'A');
        return -1;
    }
    static int char6(int code) {
        if (code <= 25) return 'a' + code;
        if (code <= 35) return '0' + (code - 26);
        if (code == 36) return '_';
        if (code == 37) return '-';
        if (code == 38) return '.';
        if (code <= 63) return 'A' + (code - 39);
        return -1;
    }
    static byte[] pack6(byte[] buf) {
        if (buf.length < 4 || buf.length > 31) return null;
        int[] codes = new int[buf.length];
        for (int i = 0; i < buf.length; i++) {
            int k = code6(buf[i] & 0xff);
            if (k < 0) return null;
            codes[i] = k;
        }
        byte[] out = new byte[(buf.length * 6 + 7) >> 3];
        int bit = 0;
        for (int c : codes) {
            for (int s = 5; s >= 0; s--) {
                if (((c >> s) & 1) == 1) out[bit / 8] |= (byte) (1 << (7 - (bit % 8)));
                bit++;
            }
        }
        return out;
    }
    static String unpack6(byte[] buf, int off, int len) {
        byte[] out = new byte[len];
        int bit = 0;
        for (int i = 0; i < len; i++) {
            int code = 0;
            for (int k = 0; k < 6; k++) {
                code = (code << 1) | ((buf[off + bit / 8] >> (7 - (bit % 8))) & 1);
                bit++;
            }
            int ch = char6(code);
            if (ch < 0) throw new IllegalArgumentException("fixstr6");
            out[i] = (byte) ch;
        }
        return new String(out, StandardCharsets.UTF_8);
    }

    public static byte[] encodeJustpack(Object value) {
        ByteBuf out = new ByteBuf();
        write(out, value);
        return out.toByteArray();
    }
    static void write(ByteBuf out, Object value) {
        if (value == null) { out.u8(0xC0); return; }
        if (Boolean.FALSE.equals(value)) { out.u8(0xC2); return; }
        if (Boolean.TRUE.equals(value)) { out.u8(0xC3); return; }
        if (value instanceof Integer || value instanceof Long) { writeInt(out, ((Number) value).longValue()); return; }
        if (value instanceof Double) { out.u8(0xCB); out.f64(((Double) value).doubleValue()); return; }
        if (value instanceof String) { writeStr(out, (String) value); return; }
        if (value instanceof List) { writeArray(out, (List<?>) value); return; }
        if (value instanceof Map) {
            Map<?, ?> map = (Map<?, ?>) value;
            if (map.size() < 16) out.u8(0x80 | map.size());
            else { out.u8(0xDF); out.u32(map.size()); }
            for (Map.Entry<?, ?> e : map.entrySet()) {
                writeStr(out, String.valueOf(e.getKey()));
                write(out, e.getValue());
            }
            return;
        }
        throw new IllegalArgumentException("JustPack にできない値です");
    }
    static void writeInt(ByteBuf out, long v) {
        if (v >= 0 && v <= 63) out.u8((int) v);
        else if (v >= -32 && v < 0) out.u8((int) (v & 0xff));
        else if (v >= -128 && v <= 127) { out.u8(0xD0); out.u8((int) (v & 0xff)); }
        else if (v >= -32768 && v <= 32767) { out.u8(0xD1); out.i16((int) v); }
        else if (v >= Integer.MIN_VALUE && v <= Integer.MAX_VALUE) { out.u8(0xD2); out.i32((int) v); }
        else { out.u8(0xD3); out.i64(v); }
    }
    static void writeStr(ByteBuf out, String s) {
        byte[] buf = s.getBytes(StandardCharsets.UTF_8);
        byte[] packed = pack6(buf);
        if (packed != null) { out.u8(0x40 | buf.length); out.bytes(packed); return; }
        if (buf.length < 32) out.u8(0xA0 | buf.length);
        else if (buf.length <= 255) { out.u8(0xD9); out.u8(buf.length); }
        else { out.u8(0xDB); out.u32(buf.length); }
        out.bytes(buf);
    }
    static void writeArray(ByteBuf out, List<?> xs) {
        boolean ints = xs.size() >= 16;
        for (Object x : xs) if (!(x instanceof Integer) && !(x instanceof Long)) ints = false;
        if (ints) {
            boolean small = true;
            for (int i = 1; i < xs.size(); i++) {
                long a = ((Number) xs.get(i)).longValue();
                long b = ((Number) xs.get(i - 1)).longValue();
                if (Math.abs(a - b) >= 128) small = false;
            }
            out.u8(small ? 0xDD : 0xDC);
            out.u8(4);
            out.u32(xs.size());
            if (small) {
                long prev = 0;
                for (int i = 0; i < xs.size(); i++) {
                    long v = ((Number) xs.get(i)).longValue();
                    writeZig(out, i == 0 ? v : v - prev);
                    prev = v;
                }
            } else {
                for (Object x : xs) out.i64(((Number) x).longValue());
            }
            return;
        }
        if (xs.size() < 16) out.u8(0x90 | xs.size());
        else { out.u8(0xDE); out.u32(xs.size()); }
        for (Object x : xs) write(out, x);
    }
    static void writeZig(ByteBuf out, long n) {
        long z = (n << 1) ^ (n >> 63);
        while (true) {
            int b = (int) (z & 0x7f);
            z >>>= 7;
            if (z != 0) b |= 0x80;
            out.u8(b);
            if (z == 0) break;
        }
    }

    public static Object decodeJustpack(byte[] buf) {
        Cursor st = new Cursor(buf);
        Object v = read(st);
        if (st.i != buf.length) throw new IllegalArgumentException("JustPack の末尾に余分なバイトがあります");
        return v;
    }
    static Object read(Cursor st) {
        int tag = st.u8();
        if (tag <= 0x3F || (tag >= 0x60 && tag <= 0x7F)) return Integer.valueOf(tag);
        if (tag >= 0x40 && tag <= 0x5F) {
            int len = tag & 0x1F;
            int n = (len * 6 + 7) >> 3;
            String s = unpack6(st.b, st.i, len);
            st.i += n;
            return s;
        }
        if (tag >= 0xE0) return Integer.valueOf(tag - 256);
        if (tag == 0xC0) return null;
        if (tag == 0xC2) return Boolean.FALSE;
        if (tag == 0xC3) return Boolean.TRUE;
        if (tag == 0xCB) return Double.valueOf(st.f64());
        if (tag == 0xD2) return Integer.valueOf(st.i32());
        if (tag == 0xD3) return Long.valueOf(st.i64());
        if (tag >= 0xA0 && tag <= 0xBF) return st.str(tag & 0x1F);
        if (tag == 0xD9) return st.str(st.u8());
        if (tag == 0xDC || tag == 0xDD) return readTarr(st, tag == 0xDD);
        if (tag >= 0x90 && tag <= 0x9F) return readItems(st, tag & 0x0F);
        if (tag == 0xDE) return readItems(st, st.u32());
        if (tag >= 0x80 && tag <= 0x8F) return readMap(st, tag & 0x0F);
        if (tag == 0xDF) return readMap(st, st.u32());
        throw new IllegalArgumentException("未知の JustPack タグ");
    }
    static List<Object> readItems(Cursor st, int n) {
        List<Object> xs = new ArrayList<Object>();
        for (int i = 0; i < n; i++) xs.add(read(st));
        return xs;
    }
    static Map<String, Object> readMap(Cursor st, int n) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        for (int i = 0; i < n; i++) out.put(String.valueOf(read(st)), read(st));
        return out;
    }
    static List<Object> readTarr(Cursor st, boolean delta) {
        int width = st.u8();
        int n = st.u32();
        List<Object> xs = new ArrayList<Object>();
        if (delta) {
            long prev = 0;
            for (int i = 0; i < n; i++) {
                long d = readZig(st);
                prev = i == 0 ? d : prev + d;
                xs.add(Long.valueOf(prev));
            }
            return xs;
        }
        for (int i = 0; i < n; i++) {
            if (width == 4) xs.add(Long.valueOf(st.i64()));
            else if (width == 3) xs.add(Integer.valueOf(st.i32()));
            else if (width == 10) xs.add(Double.valueOf(st.f64()));
            else throw new IllegalArgumentException("JP_TARR の幅");
        }
        return xs;
    }
    static long readZig(Cursor st) {
        long z = 0;
        int shift = 0;
        while (true) {
            int b = st.u8();
            z |= ((long) (b & 0x7f)) << shift;
            if ((b & 0x80) == 0) break;
            shift += 7;
        }
        return (z >>> 1) ^ -(z & 1);
    }

    static byte[] zstdRaw(byte[] data) {
        ByteBuf out = new ByteBuf();
        out.u32(0xFD2FB528);
        out.u8(0xA0);
        out.u32(data.length);
        if (data.length == 0) { out.u8(1); out.u8(0); out.u8(0); return out.toByteArray(); }
        int i = 0;
        while (i < data.length) {
            int n = Math.min(data.length - i, 128 * 1024);
            int last = i + n == data.length ? 1 : 0;
            int h = last | (n << 3);
            out.u8(h & 255); out.u8((h >> 8) & 255); out.u8((h >> 16) & 255);
            out.bytes(slice(data, i, n));
            i += n;
        }
        return out.toByteArray();
    }
    static byte[] zstdDecode(byte[] buf) {
        Cursor st = new Cursor(buf);
        if (st.u32() != 0xFD2FB528) throw new IllegalArgumentException("zstd");
        int desc = st.u8();
        if ((desc & 0x20) == 0) st.i++;
        int fcs = desc >> 6;
        st.i += fcs == 0 ? ((desc & 0x20) != 0 ? 1 : 0) : fcs == 1 ? 2 : fcs == 2 ? 4 : 8;
        ByteBuf out = new ByteBuf();
        while (true) {
            int h = st.u8() | (st.u8() << 8) | (st.u8() << 16);
            boolean last = (h & 1) != 0;
            int kind = (h >> 1) & 3;
            int size = h >> 3;
            if (kind == 0) { out.bytes(slice(buf, st.i, size)); st.i += size; }
            else if (kind == 1) { int b = st.u8(); for (int i = 0; i < size; i++) out.u8(b); }
            else throw new IllegalArgumentException("この zstd ブロックは未対応です");
            if (last) break;
        }
        return out.toByteArray();
    }
    static byte[] slice(byte[] data, int off, int n) {
        byte[] out = new byte[n];
        System.arraycopy(data, off, out, 0, n);
        return out;
    }

    static byte[] lz4Compress(byte[] src) {
        ByteBuf out = new ByteBuf();
        out.u32(src.length);
        int i = 0, anchor = 0;
        while (i + 4 <= src.length) {
            int best = 0, off = 0;
            for (int j = Math.max(0, i - 65535); j < i; j++) {
                int n = 0;
                while (i + n < src.length && src[j + n] == src[i + n] && n < 274) n++;
                if (n > best) { best = n; off = i - j; }
            }
            if (best >= 4) {
                emitLz4(out, src, anchor, i - anchor, off, best);
                i += best; anchor = i;
            } else i++;
        }
        int litLen = src.length - anchor;
        out.u8(Math.min(litLen, 15) << 4);
        if (litLen >= 15) {
            int rest = litLen - 15;
            while (rest >= 255) { out.u8(255); rest -= 255; }
            out.u8(rest);
        }
        out.bytes(slice(src, anchor, src.length - anchor));
        return out.toByteArray();
    }
    static void emitLz4(ByteBuf out, byte[] src, int litAt, int litLen, int off, int mlen) {
        int match = mlen - 4;
        out.u8((Math.min(litLen, 15) << 4) | Math.min(match, 15));
        if (litLen >= 15) {
            int rest = litLen - 15;
            while (rest >= 255) { out.u8(255); rest -= 255; }
            out.u8(rest);
        }
        out.bytes(slice(src, litAt, litLen));
        out.u8(off & 255); out.u8((off >> 8) & 255);
        if (match >= 15) {
            int rest = match - 15;
            while (rest >= 255) { out.u8(255); rest -= 255; }
            out.u8(rest);
        }
    }
    static byte[] lz4Decompress(byte[] src) {
        Cursor st = new Cursor(src);
        int expect = st.u32();
        ByteBuf out = new ByteBuf();
        while (st.i < src.length) {
            int token = st.u8();
            int lit = token >> 4;
            if (lit == 15) { int b; do { b = st.u8(); lit += b; } while (b == 255); }
            for (int k = 0; k < lit; k++) out.u8(st.u8());
            if (st.i >= src.length) break;
            int off = st.u8() | (st.u8() << 8);
            int mlen = token & 15;
            if (mlen == 15) { int b; do { b = st.u8(); mlen += b; } while (b == 255); }
            mlen += 4;
            byte[] cur = out.toByteArray();
            for (int k = 0; k < mlen; k++) out.u8(cur[cur.length - off + (k % off)] & 0xff);

        }
        byte[] raw = out.toByteArray();
        if (raw.length != expect) {

        }
        return lz4DecompressExact(src);
    }
    static byte[] lz4DecompressExact(byte[] src) {
        int expect = ByteBuffer.wrap(src).order(ByteOrder.LITTLE_ENDIAN).getInt();
        int i = 4;
        byte[] out = new byte[expect];
        int o = 0;
        while (i < src.length) {
            int token = src[i++] & 0xff;
            int lit = token >> 4;
            if (lit == 15) { int b; do { b = src[i++] & 0xff; lit += b; } while (b == 255); }
            System.arraycopy(src, i, out, o, lit); i += lit; o += lit;
            if (i >= src.length) break;
            int off = (src[i] & 0xff) | ((src[i + 1] & 0xff) << 8); i += 2;
            int mlen = token & 15;
            if (mlen == 15) { int b; do { b = src[i++] & 0xff; mlen += b; } while (b == 255); }
            mlen += 4;
            for (int k = 0; k < mlen; k++) { out[o] = out[o - off]; o++; }
        }
        if (o != expect) throw new IllegalArgumentException("LZ4 の展開長");
        return out;
    }

    static byte[] compress(int id, byte[] data) throws Exception {
        if (id == 0) return data;
        if (id == 1) return zstdRaw(data);
        if (id == 2) return lz4Compress(data);
        if (id == 3) {
            Deflater d = new Deflater(Deflater.DEFAULT_COMPRESSION, true);
            d.setInput(data); d.finish();
            byte[] buf = new byte[data.length + 64];
            int n = d.deflate(buf);
            d.end();
            return slice(buf, 0, n);
        }
        throw new IllegalArgumentException("未知の圧縮");
    }
    static byte[] decompress(int id, byte[] data, int expect) throws Exception {
        byte[] out;
        if (id == 0) out = data;
        else if (id == 1) out = zstdDecode(data);
        else if (id == 2) out = lz4DecompressExact(data);
        else if (id == 3) {
            Inflater inf = new Inflater(true);
            inf.setInput(data);
            out = new byte[expect];
            int n = inf.inflate(out);
            inf.end();
            if (n != expect) throw new IllegalArgumentException("deflate");
        } else throw new IllegalArgumentException("未知の圧縮");
        if (out.length != expect) throw new IllegalArgumentException("展開後の長さがヘッダと違います");
        return out;
    }

    public static byte[] encodeJsonbin(Object value, int compression) throws Exception {
        byte[] payload = encodeJustpack(value);
        byte[] body = compress(compression, payload);
        ByteBuf out = new ByteBuf();
        out.bytes("FJSN".getBytes(StandardCharsets.US_ASCII));
        out.u8(1);
        out.u8(compression == 0 ? 0 : 1);
        out.u8(compression);
        out.u8(3 | (2 << 4));
        out.i64(payload.length);
        out.bytes(body);
        return out.toByteArray();
    }
    public static Object decodeJsonbin(byte[] buf) throws Exception {
        if (buf.length < 16 || buf[0] != 'F' || buf[1] != 'J' || buf[2] != 'S' || buf[3] != 'N') {
            throw new IllegalArgumentException("FJSN ではありません");
        }
        int id = buf[6] & 0xff;
        int len = (int) ByteBuffer.wrap(buf, 8, 8).order(ByteOrder.LITTLE_ENDIAN).getLong();
        byte[] body = slice(buf, 16, buf.length - 16);
        return decodeJustpack(decompress(id, body, len));
    }

    static class Cursor {
        final byte[] b; int i;
        Cursor(byte[] b) { this.b = b; }
        int u8() { return b[i++] & 0xff; }
        int u32() { int v = ByteBuffer.wrap(b, i, 4).order(ByteOrder.LITTLE_ENDIAN).getInt(); i += 4; return v; }
        int i32() { return u32(); }
        long i64() { long v = ByteBuffer.wrap(b, i, 8).order(ByteOrder.LITTLE_ENDIAN).getLong(); i += 8; return v; }
        double f64() { double v = ByteBuffer.wrap(b, i, 8).order(ByteOrder.LITTLE_ENDIAN).getDouble(); i += 8; return v; }
        String str(int n) { String s = new String(b, i, n, StandardCharsets.UTF_8); i += n; return s; }
    }
    static class ByteBuf {
        byte[] b = new byte[64]; int n;
        void need(int k) { if (n + k > b.length) { byte[] nb = new byte[Math.max(b.length * 2, n + k)]; System.arraycopy(b, 0, nb, 0, n); b = nb; } }
        void u8(int v) { need(1); b[n++] = (byte) v; }
        void bytes(byte[] v) { need(v.length); System.arraycopy(v, 0, b, n, v.length); n += v.length; }
        void u32(int v) { need(4); ByteBuffer.wrap(b, n, 4).order(ByteOrder.LITTLE_ENDIAN).putInt(v); n += 4; }
        void i16(int v) { need(2); ByteBuffer.wrap(b, n, 2).order(ByteOrder.LITTLE_ENDIAN).putShort((short) v); n += 2; }
        void i32(int v) { u32(v); }
        void i64(long v) { need(8); ByteBuffer.wrap(b, n, 8).order(ByteOrder.LITTLE_ENDIAN).putLong(v); n += 8; }
        void f64(double v) { need(8); ByteBuffer.wrap(b, n, 8).order(ByteOrder.LITTLE_ENDIAN).putDouble(v); n += 8; }
        byte[] toByteArray() { return slice(b, 0, n); }
    }
}
