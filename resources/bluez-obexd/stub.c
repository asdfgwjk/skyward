/*
 * The Alpine BlueZ obexd links libicalvcal for PBAP's vCard handling. This
 * recovery loads only the OPP server plugin and never asks for a phonebook,
 * so a stub that answers the six imported entry points is enough. If PBAP
 * is ever loaded, any call into these stubs will simply fail rather than
 * parse a vCard.
 */
#define EXPORT __attribute__((visibility("default")))
EXPORT unsigned long Parse_MIME_FromFile(void) { return 0; }
EXPORT unsigned long deleteVObject(void) { return 0; }
EXPORT unsigned long fakeCString(void) { return 0; }
EXPORT unsigned long isAPropertyOf(void) { return 0; }
EXPORT unsigned long vObjectUStringZValue(void) { return 0; }
EXPORT unsigned long writeMemVObject(void) { return 0; }
