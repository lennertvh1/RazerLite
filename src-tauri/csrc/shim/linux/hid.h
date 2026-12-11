/* RazerLite shim: just enough of the Linux kernel headers for OpenRazer's razerchromacommon.c. */
#ifndef RAZERLITE_SHIM_HID_H
#define RAZERLITE_SHIM_HID_H
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <stdbool.h>
typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
typedef uint16_t __be16;
typedef unsigned long ulong;
typedef unsigned int uint;
struct hid_device;
#define KERN_WARNING ""
#define KERN_ERR ""
#define printk(...) ((void)0)
#define clamp(v, lo, hi) ((v) < (lo) ? (lo) : ((v) > (hi) ? (hi) : (v)))
#define clamp_u8(v, lo, hi) ((unsigned char)clamp(v, lo, hi))
#ifndef max
#define max(a, b) ((a) > (b) ? (a) : (b))
#endif
#ifndef min
#define min(a, b) ((a) < (b) ? (a) : (b))
#endif
#if defined(_MSC_VER) && !defined(__clang__)
#define RL_CAT2(a, b) a##b
#define RL_CAT(a, b) RL_CAT2(a, b)
#define static_assert(...) typedef char RL_CAT(razerlite_static_assert_, __LINE__)[1]
#else
#define static_assert(...) _Static_assert(__VA_ARGS__, "size")
#endif
#ifndef __has_attribute
#define __has_attribute(x) 0
#endif
#ifndef fallthrough
#define fallthrough do {} while (0)
#endif
#endif
