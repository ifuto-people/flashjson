#ifndef FLASHJSON_H
#define FLASHJSON_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct fj_value fj_value;

enum fj_kind { FJ_NULL, FJ_BOOL, FJ_INT, FJ_FLOAT, FJ_STR, FJ_ARR, FJ_MAP };

struct fj_value {
    enum fj_kind kind;
    int boolean;
    int64_t integer;
    double real;
    char *str;
    fj_value **items;
    char **keys;
    size_t len;
};

fj_value *fj_parse(const char *text, char *err, size_t err_len);
fj_value *fj_decode_jsonbin(const uint8_t *buf, size_t len, char *err, size_t err_len);
void fj_free(fj_value *v);

#ifdef __cplusplus
}
#endif

#endif
