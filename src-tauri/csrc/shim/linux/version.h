/* RazerLite shim: pretend to be a current kernel so compat.h skips its back-ports. */
#ifndef RAZERLITE_SHIM_VERSION_H
#define RAZERLITE_SHIM_VERSION_H
#define KERNEL_VERSION(a, b, c) (((a) << 16) + ((b) << 8) + (c))
#define LINUX_VERSION_CODE KERNEL_VERSION(6, 8, 0)
#endif
