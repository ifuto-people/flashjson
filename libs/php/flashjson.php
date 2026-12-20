<?php
declare(strict_types=1);

function flashjson_parse(string $text) {
    $p = new FlashJsonParser($text);
    $v = $p->value();
    $p->skip();
    if ($p->i < strlen($p->s)) {
        throw new RuntimeException('余分な入力があります');
    }
    return $v;
}

class FlashJsonParser {
    public string $s;
    public int $i = 0;
    public function __construct(string $s) { $this->s = $s; }
    public function skip(): void {
        $n = strlen($this->s);
        while (true) {
            while ($this->i < $n && ctype_space($this->s[$this->i])) $this->i++;
            if (substr($this->s, $this->i, 2) === '//') {
                while ($this->i < $n && $this->s[$this->i] !== "\n") $this->i++;
                continue;
            }
            if (substr($this->s, $this->i, 2) === '/*') {
                $end = strpos($this->s, '*/', $this->i + 2);
                if ($end === false) throw new RuntimeException('コメントが閉じていません');
                $this->i = $end + 2;
                continue;
            }
            if ($this->i < $n && $this->s[$this->i] === '@') {
                while ($this->i < $n && $this->s[$this->i] !== "\n") $this->i++;
                continue;
            }
            break;
        }
    }
    public function value() {
        $this->skip();
        $v = $this->atom();
        $this->skip();
        while (substr($this->s, $this->i, 2) === '??') {
            $this->i += 2;
            $alt = $this->atom();
            if ($v === null) $v = $alt;
            $this->skip();
        }
        return $v;
    }
    public function atom() {
        $this->skip();
        $c = $this->s[$this->i];
        if ($c === '{') return $this->object();
        if ($c === '[') return $this->array();
        if ($c === '"') return $this->str();
        if (substr($this->s, $this->i, 4) === 'true') { $this->i += 4; return true; }
        if (substr($this->s, $this->i, 5) === 'false') { $this->i += 5; return false; }
        if (substr($this->s, $this->i, 4) === 'null') { $this->i += 4; return null; }
        return $this->number();
    }
    private function object(): array {
        $this->i++;
        $out = [];
        $this->skip();
        if ($this->s[$this->i] === '}') { $this->i++; return $out; }
        while (true) {
            $this->skip();
            $key = $this->str();
            $this->skip();
            if ($this->s[$this->i] !== ':' && $this->s[$this->i] !== '=') throw new RuntimeException('キーの区切りがありません');
            $this->i++;
            $out[$key] = $this->value();
            $this->skip();
            if ($this->s[$this->i] === ',') {
                $this->i++;
                $this->skip();
                if ($this->s[$this->i] === '}') { $this->i++; return $out; }
                continue;
            }
            if ($this->s[$this->i] === '}') { $this->i++; return $out; }
            throw new RuntimeException('オブジェクトが閉じていません');
        }
    }
    private function array(): array {
        $this->i++;
        $out = [];
        $this->skip();
        if ($this->s[$this->i] === ']') { $this->i++; return $out; }
        while (true) {
            $out[] = $this->value();
            $this->skip();
            if ($this->s[$this->i] === ',') {
                $this->i++;
                $this->skip();
                if ($this->s[$this->i] === ']') { $this->i++; return $out; }
                continue;
            }
            if ($this->s[$this->i] === ']') { $this->i++; return $out; }
            throw new RuntimeException('配列が閉じていません');
        }
    }
    private function str(): string {
        $this->i++;
        $out = '';
        $n = strlen($this->s);
        while ($this->i < $n) {
            $c = $this->s[$this->i++];
            if ($c === '"') return $out;
            if ($c === '\\') {
                $e = $this->s[$this->i++];
                $out .= $e === 'n' ? "\n" : ($e === 't' ? "\t" : $e);
            } else $out .= $c;
        }
        throw new RuntimeException('文字列が閉じていません');
    }
    private function number() {
        if (!preg_match('/[+-]?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?/', substr($this->s, $this->i), $m)) {
            throw new RuntimeException('数値がありません');
        }
        $this->i += strlen($m[0]);
        return str_contains($m[0], '.') ? (float)$m[0] : (int)$m[0];
    }
}

function flashjson_zstd_decode(string $buf): string {
    if (strlen($buf) < 6 || unpack('V', substr($buf, 0, 4))[1] !== 0xFD2FB528) {
        throw new RuntimeException('zstd マジックが違います');
    }
    $desc = ord($buf[4]);
    $i = 5;
    if (($desc & 0x20) === 0) $i++;
    $dict = $desc & 3;
    $i += $dict === 0 ? 0 : ($dict === 1 ? 1 : ($dict === 2 ? 2 : 4));
    $fcs = $desc >> 6;
    $i += $fcs === 0 ? (($desc & 0x20) ? 1 : 0) : ($fcs === 1 ? 2 : ($fcs === 2 ? 4 : 8));
    $out = '';
    $n = strlen($buf);
    for (;;) {
        if ($i + 3 > $n) throw new RuntimeException('zstd ブロックが途中です');
        $h = ord($buf[$i]) | (ord($buf[$i + 1]) << 8) | (ord($buf[$i + 2]) << 16);
        $i += 3;
        $last = $h & 1;
        $kind = ($h >> 1) & 3;
        $size = $h >> 3;
        if ($kind === 0) {
            $out .= substr($buf, $i, $size);
            $i += $size;
        } elseif ($kind === 1) {
            $out .= str_repeat($buf[$i], $size);
            $i++;
        } else {
            throw new RuntimeException('この zstd ブロックは未対応です');
        }
        if ($last === 1) break;
    }
    return $out;
}

function flashjson_lz4_decode(string $src): string {
    if (strlen($src) < 4) throw new RuntimeException('LZ4 が短すぎます');
    $expect = unpack('V', substr($src, 0, 4))[1];
    $i = 4;
    $n = strlen($src);
    $out = '';
    while ($i < $n) {
        $token = ord($src[$i++]);
        $lit = $token >> 4;
        if ($lit === 15) {
            do {
                $b = ord($src[$i++]);
                $lit += $b;
            } while ($b === 255);
        }
        $out .= substr($src, $i, $lit);
        $i += $lit;
        if ($i >= $n) break;
        $off = ord($src[$i]) | (ord($src[$i + 1]) << 8);
        $i += 2;
        $mlen = $token & 15;
        if ($mlen === 15) {
            do {
                $b = ord($src[$i++]);
                $mlen += $b;
            } while ($b === 255);
        }
        $mlen += 4;
        for ($k = 0; $k < $mlen; $k++) $out .= $out[strlen($out) - $off];
    }
    if (strlen($out) !== $expect) throw new RuntimeException('LZ4 の展開長');
    return $out;
}

function flashjson_decode_jsonbin(string $buf) {
    if (substr($buf, 0, 4) !== 'FJSN') throw new RuntimeException('FJSN ではありません');
    $id = ord($buf[6]);
    $len = unpack('P', substr($buf, 8, 8))[1];
    $body = substr($buf, 16);
    if ($id === 0) $payload = $body;
    elseif ($id === 1) $payload = flashjson_zstd_decode($body);
    elseif ($id === 2) $payload = flashjson_lz4_decode($body);
    elseif ($id === 3) $payload = gzinflate($body);
    else throw new RuntimeException('未知の圧縮 ID です');
    if (strlen($payload) !== $len) throw new RuntimeException('展開後の長さがヘッダと違います');
    return flashjson_decode_justpack($payload);
}

function flashjson_decode_justpack(string $buf) {
    $i = 0;
    $v = flashjson_read($buf, $i);
    if ($i !== strlen($buf)) throw new RuntimeException('JustPack の末尾に余分なバイトがあります');
    return $v;
}

function flashjson_read(string $b, int &$i) {
    $tag = ord($b[$i++]);
    if ($tag <= 0x3F || ($tag >= 0x60 && $tag <= 0x7F)) return $tag;
    if ($tag >= 0x40 && $tag <= 0x5F) {
        $len = $tag & 0x1F;
        $n = ($len * 6 + 7) >> 3;
        $s = flashjson_unpack6(substr($b, $i, $n), $len);
        $i += $n;
        return $s;
    }
    if ($tag >= 0xE0) return $tag - 256;
    if ($tag === 0xC0) return null;
    if ($tag === 0xC2) return false;
    if ($tag === 0xC3) return true;
    if ($tag === 0xD2) { $v = unpack('l', substr($b, $i, 4))[1]; $i += 4; return $v; }
    if ($tag === 0xD3) { $v = unpack('q', substr($b, $i, 8))[1]; $i += 8; return $v; }
    if ($tag >= 0xA0 && $tag <= 0xBF) { $n = $tag & 0x1F; $s = substr($b, $i, $n); $i += $n; return $s; }
    if ($tag === 0xD9) { $n = ord($b[$i++]); $s = substr($b, $i, $n); $i += $n; return $s; }
    if ($tag === 0xDC || $tag === 0xDD) return flashjson_tarr($b, $i, $tag === 0xDD);
    if ($tag >= 0x90 && $tag <= 0x9F) return flashjson_items($b, $i, $tag & 0x0F);
    if ($tag === 0xDE) { $n = unpack('V', substr($b, $i, 4))[1]; $i += 4; return flashjson_items($b, $i, $n); }
    if ($tag >= 0x80 && $tag <= 0x8F) return flashjson_map($b, $i, $tag & 0x0F);
    if ($tag === 0xDF) { $n = unpack('V', substr($b, $i, 4))[1]; $i += 4; return flashjson_map($b, $i, $n); }
    throw new RuntimeException('未知の JustPack タグ');
}

function flashjson_items(string $b, int &$i, int $n): array {
    $out = [];
    for ($k = 0; $k < $n; $k++) $out[] = flashjson_read($b, $i);
    return $out;
}
function flashjson_map(string $b, int &$i, int $n): array {
    $out = [];
    for ($k = 0; $k < $n; $k++) {
        $key = flashjson_read($b, $i);
        $out[$key] = flashjson_read($b, $i);
    }
    return $out;
}
function flashjson_tarr(string $b, int &$i, bool $delta): array {
    $width = ord($b[$i++]);
    $n = unpack('V', substr($b, $i, 4))[1];
    $i += 4;
    $out = [];
    if ($delta) {
        $prev = 0;
        for ($k = 0; $k < $n; $k++) {
            $d = flashjson_zig($b, $i);
            $prev = $k === 0 ? $d : $prev + $d;
            $out[] = $prev;
        }
        return $out;
    }
    for ($k = 0; $k < $n; $k++) {
        if ($width === 4) { $out[] = unpack('q', substr($b, $i, 8))[1]; $i += 8; }
        elseif ($width === 3) { $out[] = unpack('l', substr($b, $i, 4))[1]; $i += 4; }
        else throw new RuntimeException('JP_TARR の幅');
    }
    return $out;
}
function flashjson_zig(string $b, int &$i): int {
    $z = 0; $shift = 0;
    while (true) {
        $x = ord($b[$i++]);
        $z |= ($x & 0x7F) << $shift;
        if (($x & 0x80) === 0) break;
        $shift += 7;
    }
    return ($z >> 1) ^ (-($z & 1));
}
function flashjson_unpack6(string $buf, int $len): string {
    $out = '';
    $bit = 0;
    for ($i = 0; $i < $len; $i++) {
        $code = 0;
        for ($k = 0; $k < 6; $k++) {
            $code = ($code << 1) | ((ord($buf[$bit >> 3]) >> (7 - ($bit & 7))) & 1);
            $bit++;
        }
        if ($code <= 25) $out .= chr(97 + $code);
        elseif ($code <= 35) $out .= chr(48 + $code - 26);
        elseif ($code === 36) $out .= '_';
        elseif ($code === 37) $out .= '-';
        elseif ($code === 38) $out .= '.';
        else $out .= chr(65 + $code - 39);
    }
    return $out;
}
