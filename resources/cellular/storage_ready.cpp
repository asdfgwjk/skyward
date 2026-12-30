// SPDX-License-Identifier: Apache-2.0
// Wait for the modem's remote-storage services, as AERA's mobile data daemon
// does before it powers the modem.  Exit 0 once both the RMTFS (14) and TFTP
// (4096) services are advertised; exit 1 on a timeout or transport failure.
//
// Built with NDK r29:
//   aarch64-linux-android30-clang++ -std=c++20 -Os -flto
//   -ffunction-sections -fdata-sections -Wl,--gc-sections
//   -fPIE -pie -static-libstdc++ -s
//   -o resources/cellular/skyward-storage-ready resources/cellular/storage_ready.cpp
#include "qmi.hpp"
#include <chrono>
#include <thread>

int main() {
  using namespace aera::mobile;
  const auto until = Clock::now() + std::chrono::milliseconds(1100);
  do {
    try {
      bool rmtfs = false, tftp = false;
      for (const auto &endpoint : Discover(nullptr, true)) {
        rmtfs |= endpoint.service == 14;
        tftp |= endpoint.service == 4096;
      }
      if (rmtfs && tftp) return 0;
    } catch (const std::exception &) {
      // The modem storage services may not be up yet; try again until the
      // deadline.
    }
    std::this_thread::sleep_for(std::chrono::milliseconds(100));
  } while (Clock::now() < until);
  return 1;
}
