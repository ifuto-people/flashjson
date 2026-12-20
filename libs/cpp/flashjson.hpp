#pragma once

#include "../c/flashjson.h"
#include <stdexcept>
#include <string>
#include <vector>

namespace flashjson {

inline fj_value *parse(const std::string &text) {
    char err[160] = {};
    fj_value *v = fj_parse(text.c_str(), err, sizeof err);
    if (!v) throw std::runtime_error(err);
    return v;
}

inline fj_value *decode_jsonbin(const std::vector<uint8_t> &bytes) {
    char err[160] = {};
    fj_value *v = fj_decode_jsonbin(bytes.data(), bytes.size(), err, sizeof err);
    if (!v) throw std::runtime_error(err);
    return v;
}

}
