package flashjson

import (
	"bytes"
	"compress/flate"
	"encoding/binary"
	"fmt"
	"io"
	"math"
	"strconv"
	"strings"
	"unicode"
)

func Parse(text string) (any, error) {
	p := &parser{s: text}
	v, err := p.value()
	if err != nil {
		return nil, err
	}
	p.skip()
	if p.i < len(p.s) {
		return nil, fmt.Errorf("余分な入力があります")
	}
	return v, nil
}

type parser struct {
	s string
	i int
}

func (p *parser) skip() {
	for {
		for p.i < len(p.s) && unicode.IsSpace(rune(p.s[p.i])) {
			p.i++
		}
		if strings.HasPrefix(p.s[p.i:], "//") {
			for p.i < len(p.s) && p.s[p.i] != '\n' {
				p.i++
			}
			continue
		}
		if strings.HasPrefix(p.s[p.i:], "/*") {
			end := strings.Index(p.s[p.i+2:], "*/")
			if end < 0 {
				return
			}
			p.i += end + 4
			continue
		}
		if p.i < len(p.s) && p.s[p.i] == '@' {
			for p.i < len(p.s) && p.s[p.i] != '\n' {
				p.i++
			}
			continue
		}
		return
	}
}

func (p *parser) value() (any, error) {
	p.skip()
	v, err := p.atom()
	if err != nil {
		return nil, err
	}
	p.skip()
	for strings.HasPrefix(p.s[p.i:], "??") {
		p.i += 2
		alt, err := p.atom()
		if err != nil {
			return nil, err
		}
		if v == nil {
			v = alt
		}
		p.skip()
	}
	return v, nil
}

func (p *parser) atom() (any, error) {
	p.skip()
	if p.i >= len(p.s) {
		return nil, fmt.Errorf("値が読めません")
	}
	switch p.s[p.i] {
	case '{':
		return p.object()
	case '[':
		return p.array()
	case '"':
		return p.str()
	}
	if strings.HasPrefix(p.s[p.i:], "true") {
		p.i += 4
		return true, nil
	}
	if strings.HasPrefix(p.s[p.i:], "false") {
		p.i += 5
		return false, nil
	}
	if strings.HasPrefix(p.s[p.i:], "null") {
		p.i += 4
		return nil, nil
	}
	return p.number()
}

func (p *parser) object() (any, error) {
	p.i++
	out := map[string]any{}
	p.skip()
	if p.i < len(p.s) && p.s[p.i] == '}' {
		p.i++
		return out, nil
	}
	for {
		p.skip()
		key, err := p.str()
		if err != nil {
			return nil, err
		}
		p.skip()
		if p.s[p.i] != ':' && p.s[p.i] != '=' {
			return nil, fmt.Errorf("キーの区切りがありません")
		}
		p.i++
		val, err := p.value()
		if err != nil {
			return nil, err
		}
		out[key] = val
		p.skip()
		if p.s[p.i] == ',' {
			p.i++
			p.skip()
			if p.s[p.i] == '}' {
				p.i++
				return out, nil
			}
			continue
		}
		if p.s[p.i] == '}' {
			p.i++
			return out, nil
		}
		return nil, fmt.Errorf("オブジェクトが閉じていません")
	}
}

func (p *parser) array() (any, error) {
	p.i++
	out := []any{}
	p.skip()
	if p.s[p.i] == ']' {
		p.i++
		return out, nil
	}
	for {
		v, err := p.value()
		if err != nil {
			return nil, err
		}
		out = append(out, v)
		p.skip()
		if p.s[p.i] == ',' {
			p.i++
			p.skip()
			if p.s[p.i] == ']' {
				p.i++
				return out, nil
			}
			continue
		}
		if p.s[p.i] == ']' {
			p.i++
			return out, nil
		}
		return nil, fmt.Errorf("配列が閉じていません")
	}
}

func (p *parser) str() (string, error) {
	if p.s[p.i] != '"' {
		return "", fmt.Errorf("文字列がありません")
	}
	p.i++
	var b strings.Builder
	for p.i < len(p.s) {
		c := p.s[p.i]
		p.i++
		if c == '"' {
			return b.String(), nil
		}
		if c == '\\' {
			e := p.s[p.i]
			p.i++
			switch e {
			case 'n':
				b.WriteByte('\n')
			case 't':
				b.WriteByte('\t')
			default:
				b.WriteByte(e)
			}
			continue
		}
		b.WriteByte(c)
	}
	return "", fmt.Errorf("文字列が閉じていません")
}

func (p *parser) number() (any, error) {
	start := p.i
	if p.s[p.i] == '-' || p.s[p.i] == '+' {
		p.i++
	}
	for p.i < len(p.s) && (p.s[p.i] == '.' || (p.s[p.i] >= '0' && p.s[p.i] <= '9')) {
		p.i++
	}
	raw := p.s[start:p.i]
	if strings.Contains(raw, ".") {
		f, err := strconv.ParseFloat(raw, 64)
		return f, err
	}
	n, err := strconv.Atoi(raw)
	return n, err
}

func DecodeJustpack(buf []byte) (any, error) {
	st := &cursor{b: buf}
	v, err := readValue(st)
	if err != nil {
		return nil, err
	}
	if st.i != len(buf) {
		return nil, fmt.Errorf("JustPack の末尾に余分なバイトがあります")
	}
	return v, nil
}

type cursor struct {
	b []byte
	i int
}

func (c *cursor) u8() (byte, error) {
	if c.i >= len(c.b) {
		return 0, io.ErrUnexpectedEOF
	}
	v := c.b[c.i]
	c.i++
	return v, nil
}

func readValue(c *cursor) (any, error) {
	tag, err := c.u8()
	if err != nil {
		return nil, err
	}
	switch {
	case tag <= 0x3f || (tag >= 0x60 && tag <= 0x7f):
		return int(tag), nil
	case tag >= 0x40 && tag <= 0x5f:
		n := int(tag & 0x1f)
		need := (n*6 + 7) >> 3
		if c.i+need > len(c.b) {
			return nil, io.ErrUnexpectedEOF
		}
		s, err := unpack6(c.b[c.i:c.i+need], n)
		c.i += need
		return s, err
	case tag >= 0xe0:
		return int(int8(tag)), nil
	case tag == 0xc0:
		return nil, nil
	case tag == 0xc2:
		return false, nil
	case tag == 0xc3:
		return true, nil
	case tag == 0xcb:
		if c.i+8 > len(c.b) {
			return nil, io.ErrUnexpectedEOF
		}
		v := math.Float64frombits(binary.LittleEndian.Uint64(c.b[c.i:]))
		c.i += 8
		return v, nil
	case tag == 0xd2:
		v := int32(binary.LittleEndian.Uint32(c.b[c.i:]))
		c.i += 4
		return int(v), nil
	case tag == 0xd3:
		v := int64(binary.LittleEndian.Uint64(c.b[c.i:]))
		c.i += 8
		return v, nil
	case tag >= 0xa0 && tag <= 0xbf:
		return readStr(c, int(tag&0x1f))
	case tag == 0xd9:
		n, err := c.u8()
		if err != nil {
			return nil, err
		}
		return readStr(c, int(n))
	case tag == 0xdc || tag == 0xdd:
		return readTarr(c, tag == 0xdd)
	case tag >= 0x90 && tag <= 0x9f:
		return readItems(c, int(tag&0x0f))
	case tag == 0xde:
		n := int(binary.LittleEndian.Uint32(c.b[c.i:]))
		c.i += 4
		return readItems(c, n)
	case tag >= 0x80 && tag <= 0x8f:
		return readMap(c, int(tag&0x0f))
	case tag == 0xdf:
		n := int(binary.LittleEndian.Uint32(c.b[c.i:]))
		c.i += 4
		return readMap(c, n)
	}
	return nil, fmt.Errorf("未知の JustPack タグ %x", tag)
}

func readStr(c *cursor, n int) (string, error) {
	if c.i+n > len(c.b) {
		return "", io.ErrUnexpectedEOF
	}
	s := string(c.b[c.i : c.i+n])
	c.i += n
	return s, nil
}

func readItems(c *cursor, n int) ([]any, error) {
	out := make([]any, 0, n)
	for i := 0; i < n; i++ {
		v, err := readValue(c)
		if err != nil {
			return nil, err
		}
		out = append(out, v)
	}
	return out, nil
}

func readMap(c *cursor, n int) (map[string]any, error) {
	out := map[string]any{}
	for i := 0; i < n; i++ {
		k, err := readValue(c)
		if err != nil {
			return nil, err
		}
		v, err := readValue(c)
		if err != nil {
			return nil, err
		}
		out[fmt.Sprint(k)] = v
	}
	return out, nil
}

func readTarr(c *cursor, delta bool) ([]any, error) {
	width, err := c.u8()
	if err != nil {
		return nil, err
	}
	n := int(binary.LittleEndian.Uint32(c.b[c.i:]))
	c.i += 4
	out := make([]any, 0, n)
	if delta {
		var prev int64
		for i := 0; i < n; i++ {
			d, err := readZig(c)
			if err != nil {
				return nil, err
			}
			if i == 0 {
				prev = d
			} else {
				prev += d
			}
			out = append(out, prev)
		}
		return out, nil
	}
	for i := 0; i < n; i++ {
		switch width {
		case 4:
			out = append(out, int64(binary.LittleEndian.Uint64(c.b[c.i:])))
			c.i += 8
		case 3:
			out = append(out, int32(binary.LittleEndian.Uint32(c.b[c.i:])))
			c.i += 4
		default:
			return nil, fmt.Errorf("JP_TARR の幅")
		}
	}
	return out, nil
}

func readZig(c *cursor) (int64, error) {
	var z uint64
	shift := 0
	for {
		b, err := c.u8()
		if err != nil {
			return 0, err
		}
		z |= uint64(b&0x7f) << shift
		if b&0x80 == 0 {
			break
		}
		shift += 7
	}
	return int64(z>>1) ^ -int64(z&1), nil
}

func unpack6(buf []byte, n int) (string, error) {
	out := make([]byte, n)
	bit := 0
	for i := 0; i < n; i++ {
		code := 0
		for k := 0; k < 6; k++ {
			code = (code << 1) | int((buf[bit/8]>>(7-(bit%8)))&1)
			bit++
		}
		ch := char6(code)
		if ch < 0 {
			return "", fmt.Errorf("fixstr6")
		}
		out[i] = byte(ch)
	}
	return string(out), nil
}

func char6(code int) int {
	switch {
	case code <= 25:
		return 'a' + code
	case code <= 35:
		return '0' + (code - 26)
	case code == 36:
		return '_'
	case code == 37:
		return '-'
	case code == 38:
		return '.'
	case code <= 63:
		return 'A' + (code - 39)
	}
	return -1
}

func zstdRawDecode(buf []byte) ([]byte, error) {
	if len(buf) < 9 || binary.LittleEndian.Uint32(buf) != 0xFD2FB528 {
		return nil, fmt.Errorf("zstd")
	}
	desc := buf[4]
	i := 5
	if desc&0x20 == 0 {
		i++
	}
	switch desc >> 6 {
	case 0:
		if desc&0x20 != 0 {
			i++
		}
	case 1:
		i += 2
	case 2:
		i += 4
	default:
		i += 8
	}
	var out []byte
	for {
		if i+3 > len(buf) {
			return nil, fmt.Errorf("zstd ブロックが途中です")
		}
		h := int(buf[i]) | int(buf[i+1])<<8 | int(buf[i+2])<<16
		i += 3
		last, kind, size := h&1, (h>>1)&3, h>>3
		switch kind {
		case 0:
			out = append(out, buf[i:i+size]...)
			i += size
		case 1:
			for n := 0; n < size; n++ {
				out = append(out, buf[i])
			}
			i++
		default:
			return nil, fmt.Errorf("この zstd ブロックは未対応です")
		}
		if last == 1 {
			break
		}
	}
	return out, nil
}

func lz4Decode(src []byte) ([]byte, error) {
	if len(src) < 4 {
		return nil, fmt.Errorf("LZ4")
	}
	expect := int(binary.LittleEndian.Uint32(src))
	i := 4
	out := make([]byte, 0, expect)
	for i < len(src) {
		token := src[i]
		i++
		lit := int(token >> 4)
		if lit == 15 {
			for {
				b := src[i]
				i++
				lit += int(b)
				if b != 255 {
					break
				}
			}
		}
		out = append(out, src[i:i+lit]...)
		i += lit
		if i >= len(src) {
			break
		}
		off := int(src[i]) | int(src[i+1])<<8
		i += 2
		mlen := int(token & 15)
		if mlen == 15 {
			for {
				b := src[i]
				i++
				mlen += int(b)
				if b != 255 {
					break
				}
			}
		}
		mlen += 4
		for k := 0; k < mlen; k++ {
			out = append(out, out[len(out)-off])
		}
	}
	if len(out) != expect {
		return nil, fmt.Errorf("LZ4 の展開長")
	}
	return out, nil
}

func DecodeJsonbin(buf []byte) (any, error) {
	if len(buf) < 16 || string(buf[:4]) != "FJSN" {
		return nil, fmt.Errorf("FJSN ではありません")
	}
	id := buf[6]
	n := int(binary.LittleEndian.Uint64(buf[8:]))
	body := buf[16:]
	var payload []byte
	var err error
	switch id {
	case 0:
		payload = body
	case 1:
		payload, err = zstdRawDecode(body)
	case 2:
		payload, err = lz4Decode(body)
	case 3:
		r := flate.NewReader(bytes.NewReader(body))
		payload, err = io.ReadAll(r)
		r.Close()
	default:
		return nil, fmt.Errorf("未知の圧縮 ID です")
	}
	if err != nil {
		return nil, err
	}
	if len(payload) != n {
		return nil, fmt.Errorf("展開後の長さがヘッダと違います")
	}
	return DecodeJustpack(payload)
}
