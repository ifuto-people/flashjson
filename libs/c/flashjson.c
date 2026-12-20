#include "flashjson.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    const char *s;
    size_t i;
    size_t n;
} parser;

static void skip(parser *p) {
    while (p->i < p->n) {
        while (p->i < p->n && (p->s[p->i] == ' ' || p->s[p->i] == '\n' || p->s[p->i] == '\r' || p->s[p->i] == '\t')) p->i++;
        if (p->i + 1 < p->n && p->s[p->i] == '/' && p->s[p->i + 1] == '/') {
            while (p->i < p->n && p->s[p->i] != '\n') p->i++;
            continue;
        }
        if (p->i < p->n && p->s[p->i] == '@') {
            while (p->i < p->n && p->s[p->i] != '\n') p->i++;
            continue;
        }
        break;
    }
}

static fj_value *make(enum fj_kind kind) {
    fj_value *v = calloc(1, sizeof(*v));
    if (v) v->kind = kind;
    return v;
}

static fj_value *parse_value(parser *p, char *err, size_t err_len);

static fj_value *parse_string(parser *p, char *err, size_t err_len) {
    if (p->s[p->i] != '"') {
        snprintf(err, err_len, "文字列がありません");
        return NULL;
    }
    p->i++;
    size_t cap = 16, len = 0;
    char *out = malloc(cap);
    while (p->i < p->n) {
        char c = p->s[p->i++];
        if (c == '"') {
            out[len] = 0;
            fj_value *v = make(FJ_STR);
            v->str = out;
            return v;
        }
        if (c == '\\' && p->i < p->n) {
            char e = p->s[p->i++];
            c = e == 'n' ? '\n' : e == 't' ? '\t' : e;
        }
        if (len + 1 >= cap) {
            cap *= 2;
            out = realloc(out, cap);
        }
        out[len++] = c;
    }
    free(out);
    snprintf(err, err_len, "文字列が閉じていません");
    return NULL;
}

static fj_value *parse_value(parser *p, char *err, size_t err_len) {
    skip(p);
    if (p->i >= p->n) {
        snprintf(err, err_len, "値が読めません");
        return NULL;
    }
    char c = p->s[p->i];
    if (c == '"') return parse_string(p, err, err_len);
    if (c == '{') {
        p->i++;
        fj_value *v = make(FJ_MAP);
        skip(p);
        if (p->s[p->i] == '}') { p->i++; return v; }
        for (;;) {
            fj_value *key = parse_string(p, err, err_len);
            if (!key) { fj_free(v); return NULL; }
            skip(p);
            if (p->s[p->i] != ':' && p->s[p->i] != '=') {
                fj_free(key); fj_free(v);
                snprintf(err, err_len, "キーの区切りがありません");
                return NULL;
            }
            p->i++;
            fj_value *val = parse_value(p, err, err_len);
            if (!val) { fj_free(key); fj_free(v); return NULL; }
            v->keys = realloc(v->keys, (v->len + 1) * sizeof(char *));
            v->items = realloc(v->items, (v->len + 1) * sizeof(fj_value *));
            v->keys[v->len] = key->str;
            key->str = NULL;
            fj_free(key);
            v->items[v->len] = val;
            v->len++;
            skip(p);
            if (p->s[p->i] == ',') { p->i++; skip(p); if (p->s[p->i] == '}') { p->i++; return v; } continue; }
            if (p->s[p->i] == '}') { p->i++; return v; }
            fj_free(v);
            snprintf(err, err_len, "オブジェクトが閉じていません");
            return NULL;
        }
    }
    if (c == '[') {
        p->i++;
        fj_value *v = make(FJ_ARR);
        skip(p);
        if (p->s[p->i] == ']') { p->i++; return v; }
        for (;;) {
            fj_value *item = parse_value(p, err, err_len);
            if (!item) { fj_free(v); return NULL; }
            v->items = realloc(v->items, (v->len + 1) * sizeof(fj_value *));
            v->items[v->len++] = item;
            skip(p);
            if (p->s[p->i] == ',') { p->i++; skip(p); if (p->s[p->i] == ']') { p->i++; return v; } continue; }
            if (p->s[p->i] == ']') { p->i++; return v; }
            fj_free(v);
            snprintf(err, err_len, "配列が閉じていません");
            return NULL;
        }
    }
    if (strncmp(p->s + p->i, "true", 4) == 0) { p->i += 4; fj_value *v = make(FJ_BOOL); v->boolean = 1; return v; }
    if (strncmp(p->s + p->i, "false", 5) == 0) { p->i += 5; fj_value *v = make(FJ_BOOL); return v; }
    if (strncmp(p->s + p->i, "null", 4) == 0) { p->i += 4; return make(FJ_NULL); }
    char *end = NULL;
    double d = strtod(p->s + p->i, &end);
    if (end == p->s + p->i) {
        snprintf(err, err_len, "値が読めません");
        return NULL;
    }
    p->i = (size_t)(end - p->s);
    fj_value *v = make(FJ_FLOAT);
    v->real = d;
    v->integer = (int64_t)d;
    if ((double)v->integer == d) v->kind = FJ_INT;
    return v;
}

fj_value *fj_parse(const char *text, char *err, size_t err_len) {
    parser p = { text, 0, strlen(text) };
    fj_value *v = parse_value(&p, err, err_len);
    if (!v) return NULL;
    skip(&p);
    if (p.i < p.n) {
        fj_free(v);
        snprintf(err, err_len, "余分な入力があります");
        return NULL;
    }
    return v;
}

static uint32_t u32le(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}
static uint64_t u64le(const uint8_t *p) {
    return (uint64_t)u32le(p) | ((uint64_t)u32le(p + 4) << 32);
}

static char *unpack6(const uint8_t *buf, int len) {
    char *out = malloc((size_t)len + 1);
    int bit = 0;
    for (int i = 0; i < len; i++) {
        int code = 0;
        for (int k = 0; k < 6; k++) {
            code = (code << 1) | ((buf[bit / 8] >> (7 - (bit % 8))) & 1);
            bit++;
        }
        if (code <= 25) out[i] = (char)('a' + code);
        else if (code <= 35) out[i] = (char)('0' + code - 26);
        else if (code == 36) out[i] = '_';
        else if (code == 37) out[i] = '-';
        else if (code == 38) out[i] = '.';
        else out[i] = (char)('A' + code - 39);
    }
    out[len] = 0;
    return out;
}

static fj_value *read_jp(const uint8_t *b, size_t n, size_t *i, char *err, size_t err_len);

static int64_t read_zig(const uint8_t *b, size_t n, size_t *i) {
    uint64_t z = 0;
    int shift = 0;
    for (;;) {
        uint8_t x = b[(*i)++];
        z |= (uint64_t)(x & 0x7f) << shift;
        if ((x & 0x80) == 0) break;
        shift += 7;
        if (*i > n) break;
    }
    return (int64_t)(z >> 1) ^ -(int64_t)(z & 1);
}

static fj_value *read_jp(const uint8_t *b, size_t n, size_t *i, char *err, size_t err_len) {
    if (*i >= n) { snprintf(err, err_len, "JustPack が途中で終わっています"); return NULL; }
    uint8_t tag = b[(*i)++];
    if (tag <= 0x3f || (tag >= 0x60 && tag <= 0x7f)) {
        fj_value *v = make(FJ_INT); v->integer = tag; return v;
    }
    if (tag >= 0x40 && tag <= 0x5f) {
        int len = tag & 0x1f;
        int need = (len * 6 + 7) >> 3;
        fj_value *v = make(FJ_STR);
        v->str = unpack6(b + *i, len);
        *i += (size_t)need;
        return v;
    }
    if (tag >= 0xe0) { fj_value *v = make(FJ_INT); v->integer = (int8_t)tag; return v; }
    if (tag == 0xc0) return make(FJ_NULL);
    if (tag == 0xc2) return make(FJ_BOOL);
    if (tag == 0xc3) { fj_value *v = make(FJ_BOOL); v->boolean = 1; return v; }
    if (tag == 0xd2) {
        fj_value *v = make(FJ_INT);
        v->integer = (int32_t)u32le(b + *i);
        *i += 4;
        return v;
    }
    if (tag == 0xd3) {
        fj_value *v = make(FJ_INT);
        v->integer = (int64_t)u64le(b + *i);
        *i += 8;
        return v;
    }
    if ((tag >= 0xa0 && tag <= 0xbf) || tag == 0xd9) {
        size_t len = tag == 0xd9 ? b[(*i)++] : (size_t)(tag & 0x1f);
        fj_value *v = make(FJ_STR);
        v->str = malloc(len + 1);
        memcpy(v->str, b + *i, len);
        v->str[len] = 0;
        *i += len;
        return v;
    }
    if (tag == 0xdc || tag == 0xdd) {
        uint8_t width = b[(*i)++];
        uint32_t count = u32le(b + *i);
        *i += 4;
        fj_value *v = make(FJ_ARR);
        v->items = calloc(count, sizeof(fj_value *));
        v->len = count;
        int64_t prev = 0;
        for (uint32_t k = 0; k < count; k++) {
            fj_value *item = make(FJ_INT);
            if (tag == 0xdd) {
                int64_t d = read_zig(b, n, i);
                prev = k == 0 ? d : prev + d;
                item->integer = prev;
            } else if (width == 4) {
                item->integer = (int64_t)u64le(b + *i);
                *i += 8;
            } else if (width == 3) {
                item->integer = (int32_t)u32le(b + *i);
                *i += 4;
            }
            v->items[k] = item;
        }
        return v;
    }
    if ((tag >= 0x90 && tag <= 0x9f) || tag == 0xde) {
        uint32_t count = tag == 0xde ? u32le(b + *i) : (uint32_t)(tag & 0x0f);
        if (tag == 0xde) *i += 4;
        fj_value *v = make(FJ_ARR);
        v->items = calloc(count, sizeof(fj_value *));
        v->len = count;
        for (uint32_t k = 0; k < count; k++) v->items[k] = read_jp(b, n, i, err, err_len);
        return v;
    }
    if ((tag >= 0x80 && tag <= 0x8f) || tag == 0xdf) {
        uint32_t count = tag == 0xdf ? u32le(b + *i) : (uint32_t)(tag & 0x0f);
        if (tag == 0xdf) *i += 4;
        fj_value *v = make(FJ_MAP);
        v->keys = calloc(count, sizeof(char *));
        v->items = calloc(count, sizeof(fj_value *));
        v->len = count;
        for (uint32_t k = 0; k < count; k++) {
            fj_value *key = read_jp(b, n, i, err, err_len);
            v->keys[k] = key && key->str ? key->str : strdup("");
            if (key) { key->str = NULL; fj_free(key); }
            v->items[k] = read_jp(b, n, i, err, err_len);
        }
        return v;
    }
    snprintf(err, err_len, "未知の JustPack タグ");
    return NULL;
}

typedef struct {
    const uint8_t *data;
    size_t n;
    size_t i;
    unsigned bit;
    unsigned acc;
} bits_t;

static int bits_get(bits_t *b, unsigned nbits, unsigned *out) {
    while (b->bit < nbits) {
        if (b->i >= b->n) return 0;
        b->acc |= (unsigned)b->data[b->i++] << b->bit;
        b->bit += 8;
    }
    *out = b->acc & ((1u << nbits) - 1u);
    b->acc >>= nbits;
    b->bit -= nbits;
    return 1;
}

typedef struct {
    uint16_t code[320];
    uint8_t len[320];
    uint16_t sym[320];
    int count;
} huff_t;

static int huff_build(huff_t *h, const uint8_t *lengths, int n) {
    int bl[16] = {0};
    h->count = 0;
    for (int i = 0; i < n; i++) {
        if (lengths[i] > 15) return 0;
        if (lengths[i]) bl[lengths[i]]++;
    }
    uint16_t next[16] = {0};
    uint16_t code = 0;
    for (int bits = 1; bits <= 15; bits++) {
        code = (uint16_t)((code + bl[bits - 1]) << 1);
        next[bits] = code;
    }
    for (int sym = 0; sym < n; sym++) {
        uint8_t len = lengths[sym];
        if (!len) continue;
        h->code[h->count] = next[len]++;
        h->len[h->count] = len;
        h->sym[h->count] = (uint16_t)sym;
        h->count++;
    }
    return 1;
}

static int huff_decode(const huff_t *h, bits_t *b, unsigned *sym) {
    unsigned code = 0;
    for (unsigned len = 1; len <= 15; len++) {
        unsigned bit;
        if (!bits_get(b, 1, &bit)) return 0;
        code = (code << 1) | bit;
        for (int i = 0; i < h->count; i++) {
            if (h->len[i] == len && h->code[i] == code) {
                *sym = h->sym[i];
                return 1;
            }
        }
    }
    return 0;
}

static const uint16_t LEN_BASE[29] = {3,4,5,6,7,8,9,10,11,13,15,17,19,23,27,31,35,43,51,59,67,83,99,115,131,163,195,227,258};
static const uint8_t LEN_EXTRA[29] = {0,0,0,0,0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3,4,4,4,4,5,5,5,5,0};
static const uint16_t DIST_BASE[30] = {1,2,3,4,5,7,9,13,17,25,33,49,65,97,129,193,257,385,513,769,1025,1537,2049,3073,4097,6145,8193,12289,16385,24577};
static const uint8_t DIST_EXTRA[30] = {0,0,0,0,1,1,2,2,3,3,4,4,5,5,6,6,7,7,8,8,9,9,10,10,11,11,12,12,13,13};

static int inflate_block(bits_t *bits, const huff_t *lit, const huff_t *dist, uint8_t **out, size_t *len, size_t *cap) {
    for (;;) {
        unsigned sym;
        if (!huff_decode(lit, bits, &sym)) return 0;
        if (sym < 256) {
            if (*len + 1 > *cap) {
                *cap = *cap ? *cap * 2 : 64;
                uint8_t *n = realloc(*out, *cap);
                if (!n) return 0;
                *out = n;
            }
            (*out)[(*len)++] = (uint8_t)sym;
        } else if (sym == 256) {
            return 1;
        } else if (sym >= 257 && sym <= 285) {
            unsigned idx = sym - 257;
            unsigned extra = 0, ds, d, n;
            size_t length = LEN_BASE[idx];
            if (LEN_EXTRA[idx] && !bits_get(bits, LEN_EXTRA[idx], &extra)) return 0;
            length += extra;
            if (!huff_decode(dist, bits, &ds) || ds >= 30) return 0;
            d = DIST_BASE[ds];
            if (DIST_EXTRA[ds] && !bits_get(bits, DIST_EXTRA[ds], &n)) return 0;
            else if (!DIST_EXTRA[ds]) n = 0;
            d += n;
            if (d == 0 || d > *len) return 0;
            for (size_t k = 0; k < length; k++) {
                if (*len + 1 > *cap) {
                    *cap = *cap ? *cap * 2 : 64;
                    uint8_t *nb = realloc(*out, *cap);
                    if (!nb) return 0;
                    *out = nb;
                }
                (*out)[*len] = (*out)[*len - d];
                (*len)++;
            }
        } else {
            return 0;
        }
    }
}

static int dynamic_trees(bits_t *bits, huff_t *lit, huff_t *dist) {
    unsigned hlit, hdist, hclen;
    if (!bits_get(bits, 5, &hlit) || !bits_get(bits, 5, &hdist) || !bits_get(bits, 4, &hclen)) return 0;
    hlit += 257;
    hdist += 1;
    hclen += 4;
    static const int order[19] = {16,17,18,0,8,7,9,6,10,5,11,4,12,3,13,2,14,1,15};
    uint8_t clen[19] = {0};
    for (unsigned i = 0; i < hclen; i++) {
        unsigned v;
        if (!bits_get(bits, 3, &v)) return 0;
        clen[order[i]] = (uint8_t)v;
    }
    huff_t ch;
    if (!huff_build(&ch, clen, 19)) return 0;
    uint8_t lengths[320];
    unsigned total = hlit + hdist;
    if (total > 320) return 0;
    memset(lengths, 0, total);
    unsigned i = 0;
    while (i < total) {
        unsigned sym;
        if (!huff_decode(&ch, bits, &sym)) return 0;
        if (sym <= 15) {
            lengths[i++] = (uint8_t)sym;
        } else if (sym == 16) {
            unsigned n;
            if (i == 0 || !bits_get(bits, 2, &n)) return 0;
            n += 3;
            uint8_t prev = lengths[i - 1];
            while (n--) {
                if (i >= total) return 0;
                lengths[i++] = prev;
            }
        } else if (sym == 17 || sym == 18) {
            unsigned n;
            if (!bits_get(bits, sym == 17 ? 3 : 7, &n)) return 0;
            n += sym == 17 ? 3 : 11;
            if (i + n > total) return 0;
            i += n;
        } else {
            return 0;
        }
    }
    return huff_build(lit, lengths, (int)hlit) && huff_build(dist, lengths + hlit, (int)hdist);
}

static uint8_t *inflate_raw(const uint8_t *src, size_t n, size_t expect, char *err, size_t err_len) {
    bits_t bits = {src, n, 0, 0, 0};
    uint8_t *out = NULL;
    size_t len = 0, cap = 0;
    for (;;) {
        unsigned last, kind;
        if (!bits_get(&bits, 1, &last) || !bits_get(&bits, 2, &kind)) goto fail;
        if (kind == 0) {
            bits.acc = 0;
            bits.bit = 0;
            if (bits.i + 4 > n) goto fail;
            unsigned blen = (unsigned)src[bits.i] | ((unsigned)src[bits.i + 1] << 8);
            unsigned nlen = (unsigned)src[bits.i + 2] | ((unsigned)src[bits.i + 3] << 8);
            if ((blen ^ nlen) != 0xffff) goto fail;
            bits.i += 4;
            if (bits.i + blen > n) goto fail;
            if (len + blen > cap) {
                cap = len + blen;
                uint8_t *nb = realloc(out, cap ? cap : 1);
                if (!nb) goto fail;
                out = nb;
            }
            memcpy(out + len, src + bits.i, blen);
            len += blen;
            bits.i += blen;
        } else if (kind == 1 || kind == 2) {
            huff_t lit, dist;
            if (kind == 1) {
                uint8_t litlen[288], distlen[32];
                for (int i = 0; i <= 143; i++) litlen[i] = 8;
                for (int i = 144; i <= 255; i++) litlen[i] = 9;
                for (int i = 256; i <= 279; i++) litlen[i] = 7;
                for (int i = 280; i <= 287; i++) litlen[i] = 8;
                for (int i = 0; i < 32; i++) distlen[i] = 5;
                if (!huff_build(&lit, litlen, 288) || !huff_build(&dist, distlen, 32)) goto fail;
            } else if (!dynamic_trees(&bits, &lit, &dist)) {
                goto fail;
            }
            if (!inflate_block(&bits, &lit, &dist, &out, &len, &cap)) goto fail;
        } else {
            goto fail;
        }
        if (last) break;
    }
    if (len != expect) {
        free(out);
        snprintf(err, err_len, "展開後の長さがヘッダと違います");
        return NULL;
    }
    return out;
fail:
    free(out);
    snprintf(err, err_len, "deflate を展開できません");
    return NULL;
}

static uint32_t u32le_at(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static uint8_t *zstd_decode(const uint8_t *src, size_t n, size_t *out_len, char *err, size_t err_len) {
    if (n < 6 || u32le_at(src) != 0xFD2FB528u) {
        snprintf(err, err_len, "zstd マジックが違います");
        return NULL;
    }
    uint8_t desc = src[4];
    size_t i = 5;
    if ((desc & 0x20) == 0) i++;
    unsigned dict = desc & 3;
    i += dict == 0 ? 0 : dict == 1 ? 1 : dict == 2 ? 2 : 4;
    unsigned fcs = desc >> 6;
    i += fcs == 0 ? ((desc & 0x20) ? 1 : 0) : fcs == 1 ? 2 : fcs == 2 ? 4 : 8;
    uint8_t *out = NULL;
    size_t len = 0, cap = 0;
    for (;;) {
        if (i + 3 > n) goto fail;
        unsigned h = (unsigned)src[i] | ((unsigned)src[i + 1] << 8) | ((unsigned)src[i + 2] << 16);
        i += 3;
        unsigned last = h & 1, kind = (h >> 1) & 3, size = h >> 3;
        if (kind == 0) {
            if (i + size > n) goto fail;
            if (len + size > cap) {
                cap = len + size;
                uint8_t *nb = realloc(out, cap ? cap : 1);
                if (!nb) goto fail;
                out = nb;
            }
            memcpy(out + len, src + i, size);
            len += size;
            i += size;
        } else if (kind == 1) {
            if (i >= n) goto fail;
            if (len + size > cap) {
                cap = len + size;
                uint8_t *nb = realloc(out, cap ? cap : 1);
                if (!nb) goto fail;
                out = nb;
            }
            memset(out + len, src[i], size);
            len += size;
            i++;
        } else {
            goto fail;
        }
        if (last) break;
    }
    uint8_t *fit = realloc(out, len ? len : 1);
    *out_len = len;
    return fit ? fit : out;
fail:
    free(out);
    snprintf(err, err_len, "zstd を展開できません");
    return NULL;
}

static uint8_t *lz4_decode(const uint8_t *src, size_t n, char *err, size_t err_len) {
    if (n < 4) {
        snprintf(err, err_len, "LZ4 が短すぎます");
        return NULL;
    }
    size_t expect = u32le_at(src);
    size_t i = 4, len = 0, cap = expect ? expect : 1;
    uint8_t *out = malloc(cap);
    if (!out) return NULL;
    while (i < n) {
        uint8_t token = src[i++];
        size_t lit = token >> 4;
        if (lit == 15) {
            for (;;) {
                if (i >= n) goto fail;
                uint8_t b = src[i++];
                lit += b;
                if (b != 255) break;
            }
        }
        if (i + lit > n || len + lit > expect) goto fail;
        memcpy(out + len, src + i, lit);
        len += lit;
        i += lit;
        if (i >= n) break;
        if (i + 2 > n) goto fail;
        size_t off = (size_t)src[i] | ((size_t)src[i + 1] << 8);
        i += 2;
        if (off == 0 || off > len) goto fail;
        size_t mlen = token & 15;
        if (mlen == 15) {
            for (;;) {
                if (i >= n) goto fail;
                uint8_t b = src[i++];
                mlen += b;
                if (b != 255) break;
            }
        }
        mlen += 4;
        if (len + mlen > expect) goto fail;
        for (size_t k = 0; k < mlen; k++) out[len + k] = out[len + k - off];
        len += mlen;
    }
    if (len != expect) goto fail;
    return out;
fail:
    free(out);
    snprintf(err, err_len, "LZ4 を展開できません");
    return NULL;
}

fj_value *fj_decode_jsonbin(const uint8_t *buf, size_t len, char *err, size_t err_len) {
    if (len < 16 || memcmp(buf, "FJSN", 4) != 0) {
        snprintf(err, err_len, "FJSN ではありません");
        return NULL;
    }
    uint64_t payload = u64le(buf + 8);
    const uint8_t *body = buf + 16;
    size_t body_len = len - 16;
    uint8_t *owned = NULL;
    if (buf[6] == 1) {
        owned = zstd_decode(body, body_len, &body_len, err, err_len);
        if (!owned) return NULL;
        body = owned;
    } else if (buf[6] == 2) {
        owned = lz4_decode(body, body_len, err, err_len);
        if (!owned) return NULL;
        body = owned;
        body_len = (size_t)payload;
    } else if (buf[6] == 3) {
        owned = inflate_raw(body, body_len, (size_t)payload, err, err_len);
        if (!owned) return NULL;
        body = owned;
        body_len = (size_t)payload;
    } else if (buf[6] != 0) {
        snprintf(err, err_len, "未知の圧縮 ID です");
        return NULL;
    } else if (body_len != payload) {
        snprintf(err, err_len, "jsonbin の長さがヘッダと違います");
        return NULL;
    }
    if (body_len != payload) {
        free(owned);
        snprintf(err, err_len, "展開後の長さがヘッダと違います");
        return NULL;
    }
    size_t i = 0;
    fj_value *v = read_jp(body, body_len, &i, err, err_len);
    free(owned);
    return v;
}

void fj_free(fj_value *v) {
    if (!v) return;
    free(v->str);
    for (size_t i = 0; i < v->len; i++) {
        if (v->keys) free(v->keys[i]);
        fj_free(v->items[i]);
    }
    free(v->keys);
    free(v->items);
    free(v);
}

#ifdef FJ_MAIN
int main(int argc, char **argv) {
    const char *path = argc > 1 ? argv[1] : "target/golden.jsonbin";
    FILE *f = fopen(path, "rb");
    if (!f) return 1;
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    fseek(f, 0, SEEK_SET);
    uint8_t *buf = malloc((size_t)n);
    fread(buf, 1, (size_t)n, f);
    fclose(f);
    char err[128] = {0};
    fj_value *v = fj_decode_jsonbin(buf, (size_t)n, err, sizeof err);
    free(buf);
    if (!v) { fprintf(stderr, "%s\n", err); return 1; }
    int ok = v->kind == FJ_MAP && v->len >= 2;
    fj_free(v);
    if (!ok) return 1;
    FILE *d = fopen("target/golden.deflate.jsonbin", "rb");
    if (!d) return 1;
    fseek(d, 0, SEEK_END);
    long dn = ftell(d);
    fseek(d, 0, SEEK_SET);
    uint8_t *dbuf = malloc((size_t)dn);
    fread(dbuf, 1, (size_t)dn, d);
    fclose(d);
    fj_value *dv = fj_decode_jsonbin(dbuf, (size_t)dn, err, sizeof err);
    free(dbuf);
    if (!dv) { fprintf(stderr, "%s\n", err); return 1; }
    fj_free(dv);
    const char *more[] = {"target/golden.zstd.jsonbin", "target/golden.lz4.jsonbin"};
    for (int k = 0; k < 2; k++) {
        FILE *z = fopen(more[k], "rb");
        if (!z) return 1;
        fseek(z, 0, SEEK_END);
        long zn = ftell(z);
        fseek(z, 0, SEEK_SET);
        uint8_t *zb = malloc((size_t)zn);
        fread(zb, 1, (size_t)zn, z);
        fclose(z);
        fj_value *zv = fj_decode_jsonbin(zb, (size_t)zn, err, sizeof err);
        free(zb);
        if (!zv) { fprintf(stderr, "%s\n", err); return 1; }
        fj_free(zv);
    }
    puts("c ok");
    return 0;
}
#endif
