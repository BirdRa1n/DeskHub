// Some controllers need libusb or a serial port. Their detectors are not registered, so these
// only have to exist.
#include <libusb.h>
#include "serial_port.h"

extern "C"
{
    int  LIBUSB_CALL libusb_init(libusb_context**) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    int  LIBUSB_CALL libusb_bulk_transfer(libusb_device_handle*, unsigned char, unsigned char*, int, int*, unsigned int) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    int  LIBUSB_CALL libusb_claim_interface(libusb_device_handle*, int) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    int  LIBUSB_CALL libusb_release_interface(libusb_device_handle*, int) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    void LIBUSB_CALL libusb_close(libusb_device_handle*) {}
    void LIBUSB_CALL libusb_exit(libusb_context*) {}
    int  LIBUSB_CALL libusb_control_transfer(libusb_device_handle*, uint8_t, uint8_t, uint16_t, uint16_t, unsigned char*, uint16_t, unsigned int) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    int  LIBUSB_CALL libusb_detach_kernel_driver(libusb_device_handle*, int) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    void LIBUSB_CALL libusb_free_device_list(libusb_device**, int) {}
    libusb_device* LIBUSB_CALL libusb_get_device(libusb_device_handle*) { return(nullptr); }
    int  LIBUSB_CALL libusb_get_device_descriptor(libusb_device*, libusb_device_descriptor*) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    ssize_t LIBUSB_CALL libusb_get_device_list(libusb_context*, libusb_device***) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    int  LIBUSB_CALL libusb_get_port_numbers(libusb_device*, uint8_t*, int) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    int  LIBUSB_CALL libusb_get_string_descriptor_ascii(libusb_device_handle*, uint8_t, unsigned char*, int) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    int  LIBUSB_CALL libusb_open(libusb_device*, libusb_device_handle**) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
    libusb_device_handle* LIBUSB_CALL libusb_open_device_with_vid_pid(libusb_context*, uint16_t, uint16_t) { return(nullptr); }
    int  LIBUSB_CALLV libusb_set_option(libusb_context*, libusb_option, ...) { return(LIBUSB_ERROR_NOT_SUPPORTED); }
}

serial_port::serial_port() {}
serial_port::~serial_port() {}
bool serial_port::serial_open(const char*, unsigned int) { return(false); }
void serial_port::serial_close() {}
int  serial_port::serial_read(char*, int) { return(-1); }
int  serial_port::serial_write(char*, int) { return(-1); }
void serial_port::serial_flush_rx() {}
void serial_port::serial_flush_tx() {}
void serial_port::serial_set_dtr(bool) {}
void serial_port::serial_set_rts(bool) {}
int  serial_port::serial_available() { return(0); }
