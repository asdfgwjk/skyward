/*
 * AERA's fingerprint helper is built against Android 16's libbinder_ndk and
 * references this API 36 function for binder trace names.  The recovery's
 * libbinder_ndk is older.  This no-op supplies the symbol to the helper only;
 * binder transaction behaviour is unchanged.
 */
#include <stddef.h>

void AIBinder_Class_setTransactionCodeToFunctionNameMap(void *clazz, const char **transactionCodeToFunctionMap, size_t length) {
    (void)clazz;
    (void)transactionCodeToFunctionMap;
    (void)length;
}
