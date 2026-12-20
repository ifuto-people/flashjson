using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Text;

public static class FlashJson
{
    public static object Parse(string text)
    {
        var p = new Parser(text);
        var v = p.Value();
        p.Skip();
        if (p.I < p.S.Length) throw new InvalidOperationException("余分な入力があります");
        return v;
    }

    public static object DecodeJsonbin(byte[] buf)
    {
        if (buf.Length < 16 || Encoding.ASCII.GetString(buf, 0, 4) != "FJSN")
            throw new InvalidOperationException("FJSN ではありません");
        int id = buf[6];
        int len = (int)BitConverter.ToUInt64(buf, 8);
        byte[] body = new byte[buf.Length - 16];
        Buffer.BlockCopy(buf, 16, body, 0, body.Length);
        byte[] payload;
        if (id == 0) payload = body;
        else if (id == 1) payload = ZstdDecode(body);
        else if (id == 2) payload = Lz4Decode(body);
        else if (id == 3)
        {
            using var input = new MemoryStream(body);
            using var deflate = new DeflateStream(input, CompressionMode.Decompress);
            using var output = new MemoryStream();
            deflate.CopyTo(output);
            payload = output.ToArray();
        }
        else throw new InvalidOperationException("未知の圧縮 ID です");
        if (payload.Length != len) throw new InvalidOperationException("展開後の長さがヘッダと違います");
        return DecodeJustpack(payload);
    }

    static byte[] ZstdDecode(byte[] buf)
    {
        if (buf.Length < 6 || BitConverter.ToUInt32(buf, 0) != 0xFD2FB528u)
            throw new InvalidOperationException("zstd マジックが違います");
        int desc = buf[4];
        int i = 5;
        if ((desc & 0x20) == 0) i++;
        int dict = desc & 3;
        i += dict == 0 ? 0 : dict == 1 ? 1 : dict == 2 ? 2 : 4;
        int fcs = desc >> 6;
        i += fcs == 0 ? ((desc & 0x20) != 0 ? 1 : 0) : fcs == 1 ? 2 : fcs == 2 ? 4 : 8;
        var output = new MemoryStream();
        for (;;)
        {
            int h = buf[i] | (buf[i + 1] << 8) | (buf[i + 2] << 16);
            i += 3;
            int last = h & 1, kind = (h >> 1) & 3, size = h >> 3;
            if (kind == 0)
            {
                output.Write(buf, i, size);
                i += size;
            }
            else if (kind == 1)
            {
                for (int n = 0; n < size; n++) output.WriteByte(buf[i]);
                i++;
            }
            else throw new InvalidOperationException("この zstd ブロックは未対応です");
            if (last == 1) break;
        }
        return output.ToArray();
    }

    static byte[] Lz4Decode(byte[] src)
    {
        if (src.Length < 4) throw new InvalidOperationException("LZ4 が短すぎます");
        int expect = BitConverter.ToInt32(src, 0);
        int i = 4;
        var output = new List<byte>(expect);
        while (i < src.Length)
        {
            int token = src[i++];
            int lit = token >> 4;
            if (lit == 15)
            {
                int b;
                do { b = src[i++]; lit += b; } while (b == 255);
            }
            for (int k = 0; k < lit; k++) output.Add(src[i++]);
            if (i >= src.Length) break;
            int off = src[i] | (src[i + 1] << 8);
            i += 2;
            int mlen = token & 15;
            if (mlen == 15)
            {
                int b;
                do { b = src[i++]; mlen += b; } while (b == 255);
            }
            mlen += 4;
            for (int k = 0; k < mlen; k++) output.Add(output[output.Count - off]);
        }
        if (output.Count != expect) throw new InvalidOperationException("LZ4 の展開長");
        return output.ToArray();
    }

    public static object DecodeJustpack(byte[] buf)
    {
        int i = 0;
        var v = Read(buf, ref i);
        if (i != buf.Length) throw new InvalidOperationException("JustPack の末尾に余分なバイトがあります");
        return v;
    }

    static object Read(byte[] b, ref int i)
    {
        int tag = b[i++];
        if (tag <= 0x3F || (tag >= 0x60 && tag <= 0x7F)) return tag;
        if (tag >= 0x40 && tag <= 0x5F)
        {
            int len = tag & 0x1F;
            int n = (len * 6 + 7) >> 3;
            string s = Unpack6(b, i, len);
            i += n;
            return s;
        }
        if (tag >= 0xE0) return tag - 256;
        if (tag == 0xC0) return null;
        if (tag == 0xC2) return false;
        if (tag == 0xC3) return true;
        if (tag == 0xD2) { int v = BitConverter.ToInt32(b, i); i += 4; return v; }
        if (tag == 0xD3) { long v = BitConverter.ToInt64(b, i); i += 8; return v; }
        if (tag >= 0xA0 && tag <= 0xBF) return TakeStr(b, ref i, tag & 0x1F);
        if (tag == 0xD9) return TakeStr(b, ref i, b[i++]);
        if (tag == 0xDC || tag == 0xDD) return ReadTarr(b, ref i, tag == 0xDD);
        if (tag >= 0x90 && tag <= 0x9F) return ReadItems(b, ref i, tag & 0x0F);
        if (tag == 0xDE) { int n = BitConverter.ToInt32(b, i); i += 4; return ReadItems(b, ref i, n); }
        if (tag >= 0x80 && tag <= 0x8F) return ReadMap(b, ref i, tag & 0x0F);
        if (tag == 0xDF) { int n = BitConverter.ToInt32(b, i); i += 4; return ReadMap(b, ref i, n); }
        throw new InvalidOperationException("未知の JustPack タグ");
    }

    static string TakeStr(byte[] b, ref int i, int n)
    {
        string s = Encoding.UTF8.GetString(b, i, n);
        i += n;
        return s;
    }

    static List<object> ReadItems(byte[] b, ref int i, int n)
    {
        var xs = new List<object>();
        for (int k = 0; k < n; k++) xs.Add(Read(b, ref i));
        return xs;
    }

    static Dictionary<string, object> ReadMap(byte[] b, ref int i, int n)
    {
        var map = new Dictionary<string, object>();
        for (int k = 0; k < n; k++)
        {
            string key = Convert.ToString(Read(b, ref i));
            map[key] = Read(b, ref i);
        }
        return map;
    }

    static List<object> ReadTarr(byte[] b, ref int i, bool delta)
    {
        int width = b[i++];
        int n = BitConverter.ToInt32(b, i);
        i += 4;
        var xs = new List<object>();
        if (delta)
        {
            long prev = 0;
            for (int k = 0; k < n; k++)
            {
                long d = ReadZig(b, ref i);
                prev = k == 0 ? d : prev + d;
                xs.Add(prev);
            }
            return xs;
        }
        for (int k = 0; k < n; k++)
        {
            if (width == 4) { xs.Add(BitConverter.ToInt64(b, i)); i += 8; }
            else if (width == 3) { xs.Add(BitConverter.ToInt32(b, i)); i += 4; }
            else throw new InvalidOperationException("JP_TARR の幅");
        }
        return xs;
    }

    static long ReadZig(byte[] b, ref int i)
    {
        ulong z = 0;
        int shift = 0;
        while (true)
        {
            int x = b[i++];
            z |= (ulong)(x & 0x7F) << shift;
            if ((x & 0x80) == 0) break;
            shift += 7;
        }
        return (long)(z >> 1) ^ -(long)(z & 1);
    }

    static string Unpack6(byte[] buf, int off, int len)
    {
        var chars = new char[len];
        int bit = 0;
        for (int i = 0; i < len; i++)
        {
            int code = 0;
            for (int k = 0; k < 6; k++)
            {
                code = (code << 1) | ((buf[off + bit / 8] >> (7 - (bit % 8))) & 1);
                bit++;
            }
            chars[i] = code <= 25 ? (char)('a' + code)
                : code <= 35 ? (char)('0' + code - 26)
                : code == 36 ? '_'
                : code == 37 ? '-'
                : code == 38 ? '.'
                : (char)('A' + code - 39);
        }
        return new string(chars);
    }

    sealed class Parser
    {
        public readonly string S;
        public int I;
        public Parser(string s) { S = s; }
        public void Skip()
        {
            while (true)
            {
                while (I < S.Length && char.IsWhiteSpace(S[I])) I++;
                if (I + 1 < S.Length && S[I] == '/' && S[I + 1] == '/')
                {
                    while (I < S.Length && S[I] != '\n') I++;
                    continue;
                }
                if (I < S.Length && S[I] == '@')
                {
                    while (I < S.Length && S[I] != '\n') I++;
                    continue;
                }
                break;
            }
        }
        public object Value()
        {
            Skip();
            object v = Atom();
            Skip();
            while (I + 1 < S.Length && S[I] == '?' && S[I + 1] == '?')
            {
                I += 2;
                object alt = Atom();
                if (v == null) v = alt;
                Skip();
            }
            return v;
        }
        object Atom()
        {
            Skip();
            char c = S[I];
            if (c == '{') return Obj();
            if (c == '[') return Arr();
            if (c == '"') return Str();
            if (S.Substring(I).StartsWith("true")) { I += 4; return true; }
            if (S.Substring(I).StartsWith("false")) { I += 5; return false; }
            if (S.Substring(I).StartsWith("null")) { I += 4; return null; }
            return Num();
        }
        Dictionary<string, object> Obj()
        {
            I++;
            var map = new Dictionary<string, object>();
            Skip();
            if (S[I] == '}') { I++; return map; }
            while (true)
            {
                Skip();
                string key = Str();
                Skip();
                if (S[I] != ':' && S[I] != '=') throw new InvalidOperationException("キーの区切りがありません");
                I++;
                map[key] = Value();
                Skip();
                if (S[I] == ',') { I++; Skip(); if (S[I] == '}') { I++; return map; } continue; }
                if (S[I] == '}') { I++; return map; }
                throw new InvalidOperationException("オブジェクトが閉じていません");
            }
        }
        List<object> Arr()
        {
            I++;
            var xs = new List<object>();
            Skip();
            if (S[I] == ']') { I++; return xs; }
            while (true)
            {
                xs.Add(Value());
                Skip();
                if (S[I] == ',') { I++; Skip(); if (S[I] == ']') { I++; return xs; } continue; }
                if (S[I] == ']') { I++; return xs; }
                throw new InvalidOperationException("配列が閉じていません");
            }
        }
        string Str()
        {
            I++;
            var sb = new StringBuilder();
            while (I < S.Length)
            {
                char c = S[I++];
                if (c == '"') return sb.ToString();
                if (c == '\\')
                {
                    char e = S[I++];
                    sb.Append(e == 'n' ? '\n' : e == 't' ? '\t' : e);
                }
                else sb.Append(c);
            }
            throw new InvalidOperationException("文字列が閉じていません");
        }
        object Num()
        {
            int start = I;
            if (S[I] == '-' || S[I] == '+') I++;
            while (I < S.Length && (char.IsDigit(S[I]) || S[I] == '.')) I++;
            string raw = S.Substring(start, I - start);
            if (raw.Contains(".")) return double.Parse(raw, System.Globalization.CultureInfo.InvariantCulture);
            return int.Parse(raw);
        }
    }
}
