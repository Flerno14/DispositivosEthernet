#include <stddef.h>
#include "dhnetsdk.h"
// Compile-only checks for General_NetSDK_Eng_Win64_IS_V3.061.0000002.0.R.261113
static_assert(sizeof(void*) == 8);
static_assert(sizeof(DEVICE_IP_SEARCH_INFO) == 16400);
static_assert(offsetof(DEVICE_IP_SEARCH_INFO, szIP) == 8);
static_assert(offsetof(DEVICE_IP_SEARCH_INFO, cbSearchDevicesEx) == 16392);
static_assert(sizeof(NET_IN_INIT_DEVICE_ACCOUNT) == 480);
static_assert(sizeof(NET_OUT_INIT_DEVICE_ACCOUNT) == 4);
static_assert(offsetof(NET_IN_INIT_DEVICE_ACCOUNT, szMac) == 4);
static_assert(offsetof(NET_IN_INIT_DEVICE_ACCOUNT, szUserName) == 44);
static_assert(offsetof(NET_IN_INIT_DEVICE_ACCOUNT, szPwd) == 172);
static_assert(offsetof(NET_IN_INIT_DEVICE_ACCOUNT, szMail) == 332);
static_assert(offsetof(NET_IN_INIT_DEVICE_ACCOUNT, byPwdResetWay) == 397);
#define FIELD(name, n) static_assert(offsetof(DEVICE_NET_INFO_EX, name) == n)
FIELD(szIP,4);
FIELD(nPort,68);
FIELD(szSubmask,72);
FIELD(szGateway,136);
FIELD(szMac,200);
FIELD(szDeviceType,240);
FIELD(szSerialNo,364);
FIELD(szDevSoftVersion,412);
FIELD(szDetailType,540);
FIELD(nHttpPort,796);
FIELD(byInitStatus,876);
FIELD(byPwdResetWay,877);
FIELD(szNewDetailType,879);

static_assert(sizeof(DEVICE_NET_INFO_EX2)==7328);
static_assert(sizeof(NET_IN_MODIFY_IP)==19492);
static_assert(offsetof(NET_IN_MODIFY_IP,stuDevNetInfo)==4);
FIELD(bDhcpEn,274);
FIELD(szUserName,764);
FIELD(szPassWord,780);
static_assert(sizeof(DH_SDCARD_STATE)==3076);
