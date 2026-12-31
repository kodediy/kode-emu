// The Kode Dot as a USB host. It says on the console what is plugged into its
// USB-C and tries it: a keyboard's or a mouse's reports are printed, a disk is
// mounted, listed, written and read back, a serial port is sent a line and
// what comes back is printed.
//
// What the board asks of any app that wants this:
//  - the controller is the P4's full-speed one (peripheral 1): the
//    high-speed one, which the host library takes unless told, has no pins
//    on the Kode Dot;
//  - that controller comes up on GPIO26/27, the magnetic pads. The USB-C is
//    GPIO24/25, the USB-Serial/JTAG's: the two are swapped, and the console
//    leaves the USB-C while they are;
//  - the USB-C gives no 5 V: what is plugged in needs its own.
//
// "stay" on the console within a second of the boot leaves the pads as they
// come, to see that nothing on the USB-C is found then.
#include <dirent.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#include "driver/usb_serial_jtag.h"
#include "esp_err.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "freertos/task.h"
#include "hal/usb_wrap_ll.h"
#include "soc/usb_wrap_struct.h"
#include "usb/cdc_acm_host.h"
#include "usb/hid_host.h"
#include "usb/msc_host.h"
#include "usb/msc_host_vfs.h"
#include "usb/usb_host.h"

#define SAY(...) do { printf("bench: " __VA_ARGS__); printf("\n"); fflush(stdout); } while (0)

typedef enum { HID_IN, DISK_IN, DISK_OUT, SERIAL_IN } what_t;
typedef struct {
    what_t what;
    uint8_t address;
    msc_host_device_handle_t disk;
    hid_host_device_handle_t hid;
} news_t;

static QueueHandle_t news;

static void daemon_task(void *arg)
{
    for (;;) {
        uint32_t flags;
        usb_host_lib_handle_events(portMAX_DELAY, &flags);
        if (flags & USB_HOST_LIB_EVENT_FLAGS_NO_CLIENTS) {
            usb_host_device_free_all();
        }
    }
}

// Keyboards and mice.

static void hid_said(hid_host_device_handle_t h, const hid_host_interface_event_t event, void *arg)
{
    uint8_t d[64];
    size_t n = 0;
    if (event == HID_HOST_INTERFACE_EVENT_INPUT_REPORT) {
        if (hid_host_device_get_raw_input_report_data(h, d, sizeof d, &n) == ESP_OK) {
            printf("bench: %s", (const char *)arg);
            for (size_t i = 0; i < n; i++) {
                printf(" %02x", d[i]);
            }
            printf("\n");
        }
    } else if (event == HID_HOST_INTERFACE_EVENT_DISCONNECTED) {
        SAY("%s gone", (const char *)arg);
        hid_host_device_close(h);
    }
}

// Asked from the driver's own callback, a request waits five seconds for an
// answer that only comes once the callback is done.
static void hid_new(hid_host_device_handle_t h, const hid_host_driver_event_t event, void *arg)
{
    if (event == HID_HOST_DRIVER_EVENT_CONNECTED) {
        news_t n = {.what = HID_IN, .hid = h};
        xQueueSend(news, &n, 0);
    }
}

static void hid_in(hid_host_device_handle_t h)
{
    hid_host_dev_params_t p;
    if (hid_host_device_get_params(h, &p) != ESP_OK) {
        return;
    }
    const char *name = p.proto == HID_PROTOCOL_KEYBOARD ? "keyboard" : p.proto == HID_PROTOCOL_MOUSE ? "mouse" : "hid";
    const hid_host_device_config_t c = {.callback = hid_said, .callback_arg = (void *)name};
    ESP_ERROR_CHECK_WITHOUT_ABORT(hid_host_device_open(h, &c));
    if (p.sub_class == HID_SUBCLASS_BOOT_INTERFACE) {
        ESP_ERROR_CHECK_WITHOUT_ABORT(hid_class_request_set_protocol(h, HID_REPORT_PROTOCOL_BOOT));
    }
    ESP_ERROR_CHECK_WITHOUT_ABORT(hid_host_device_start(h));
    SAY("%s in", name);
}

// Disks.

static void disk_said(const msc_host_event_t *e, void *arg)
{
    news_t n = {.what = e->event == MSC_DEVICE_CONNECTED ? DISK_IN : DISK_OUT};
    if (e->event == MSC_DEVICE_CONNECTED) {
        n.address = e->device.address;
    } else {
        n.disk = e->device.handle;
    }
    xQueueSend(news, &n, 0);
}

static msc_host_device_handle_t disk;
static msc_host_vfs_handle_t volume;

static void disk_in(uint8_t address)
{
    static uint8_t block[16 * 1024];
    if (msc_host_install_device(address, &disk) != ESP_OK) {
        SAY("disk refused");
        disk = NULL;
        return;
    }
    msc_host_device_info_t i;
    msc_host_get_device_info(disk, &i);
    SAY("disk in: %lu blocks of %lu, %04x:%04x", i.sector_count, i.sector_size, i.idVendor, i.idProduct);
    const esp_vfs_fat_mount_config_t c = {.max_files = 2, .allocation_unit_size = 4096};
    esp_err_t err = msc_host_vfs_register(disk, "/usb", &c, &volume);
    if (err != ESP_OK) {
        SAY("disk not mounted: %s", esp_err_to_name(err));
        volume = NULL;
        return;
    }
    DIR *d = opendir("/usb");
    for (struct dirent *e; d && (e = readdir(d));) {
        SAY("disk has %s", e->d_name);
    }
    if (d) {
        closedir(d);
    }
    FILE *f = fopen("/usb/hello.txt", "r");
    if (f) {
        char line[80] = "";
        fgets(line, sizeof line, f);
        fclose(f);
        SAY("hello.txt says %s", line);
    }
    // Written and read back, for what it carries and how fast.
    const int blocks = 16;
    int64_t t0 = esp_timer_get_time();
    f = fopen("/usb/from-kode.bin", "wb");
    if (!f) {
        SAY("disk is read-only");
        return;
    }
    setvbuf(f, NULL, _IONBF, 0);
    for (int b = 0; b < blocks; b++) {
        for (size_t k = 0; k < sizeof block; k++) {
            block[k] = (uint8_t)(k * 31 + b);
        }
        fwrite(block, 1, sizeof block, f);
    }
    fclose(f);
    int64_t t1 = esp_timer_get_time();
    int bad = 0;
    // read, not fread: the C library asks for a sector at a time.
    int fd = open("/usb/from-kode.bin", O_RDONLY);
    for (int b = 0; b < blocks; b++) {
        bad += read(fd, block, sizeof block) != sizeof block;
        for (size_t k = 0; k < sizeof block; k++) {
            bad += block[k] != (uint8_t)(k * 31 + b);
        }
    }
    close(fd);
    int64_t t2 = esp_timer_get_time();
    const int kb = blocks * sizeof block / 1024;
    SAY("disk wrote %d KB at %lld KB/s, read at %lld KB/s, %d bad", kb, kb * 1000000LL / (t1 - t0),
        kb * 1000000LL / (t2 - t1), bad);
}

static void disk_out(msc_host_device_handle_t which)
{
    if (volume) {
        msc_host_vfs_unregister(volume);
        volume = NULL;
    }
    if (disk) {
        msc_host_uninstall_device(which);
        disk = NULL;
    }
    SAY("disk gone");
}

// Serial ports.

static bool serial_heard(const uint8_t *data, size_t len, void *arg)
{
    SAY("serial says %.*s", (int)len, data);
    return true;
}

static void serial_said(const cdc_acm_host_dev_event_data_t *e, void *arg)
{
    if (e->type == CDC_ACM_HOST_DEVICE_DISCONNECTED) {
        SAY("serial gone");
        cdc_acm_host_close(e->data.cdc_hdl);
    }
}

static void serial_new(usb_device_handle_t dev)
{
    const usb_device_desc_t *d;
    if (usb_host_get_device_descriptor(dev, &d) == ESP_OK && d->bDeviceClass == USB_CLASS_COMM) {
        xQueueSend(news, &(news_t){.what = SERIAL_IN}, 0);
    }
}

static void serial_in(void)
{
    cdc_acm_dev_hdl_t port;
    const cdc_acm_host_device_config_t c = {
        .connection_timeout_ms = 1000, .out_buffer_size = 512, .in_buffer_size = 512,
        .event_cb = serial_said, .data_cb = serial_heard,
    };
    esp_err_t err = cdc_acm_host_open(CDC_HOST_ANY_VID, CDC_HOST_ANY_PID, 0, &c, &port);
    if (err != ESP_OK) {
        SAY("serial not opened: %s", esp_err_to_name(err));
        return;
    }
    cdc_acm_line_coding_t l = {.dwDTERate = 115200, .bDataBits = 8};
    cdc_acm_host_line_coding_set(port, &l);
    cdc_acm_host_set_control_line_state(port, true, true);
    SAY("serial in");
    const char *hello = "hello from the Kode Dot\n";
    ESP_ERROR_CHECK_WITHOUT_ABORT(cdc_acm_host_data_tx_blocking(port, (const uint8_t *)hello, strlen(hello), 1000));
}

void app_main(void)
{
    usb_serial_jtag_driver_config_t j = USB_SERIAL_JTAG_DRIVER_CONFIG_DEFAULT();
    ESP_ERROR_CHECK(usb_serial_jtag_driver_install(&j));
    news = xQueueCreate(8, sizeof(news_t));
    SAY("up");
    char word[16] = "";
    int n = usb_serial_jtag_read_bytes(word, sizeof word - 1, pdMS_TO_TICKS(1000));
    const bool stay = n > 0 && strncmp(word, "stay", 4) == 0;

    const usb_host_config_t host = {.intr_flags = ESP_INTR_FLAG_LEVEL1, .peripheral_map = BIT1};
    ESP_ERROR_CHECK(usb_host_install(&host));
    if (!stay) {
        usb_wrap_ll_phy_select(&USB_WRAP, 0);
    }
    xTaskCreate(daemon_task, "usb", 4096, NULL, 5, NULL);
    const hid_host_driver_config_t hid = {
        .create_background_task = true, .task_priority = 5, .stack_size = 4096, .callback = hid_new};
    ESP_ERROR_CHECK(hid_host_install(&hid));
    const msc_host_driver_config_t msc = {
        .create_backround_task = true, .task_priority = 5, .stack_size = 4096, .callback = disk_said};
    ESP_ERROR_CHECK(msc_host_install(&msc));
    const cdc_acm_host_driver_config_t cdc = {
        .driver_task_stack_size = 4096, .driver_task_priority = 5, .new_dev_cb = serial_new};
    ESP_ERROR_CHECK(cdc_acm_host_install(&cdc));
    SAY("host on the %s", stay ? "magnetic pads" : "USB-C");

    for (news_t e; xQueueReceive(news, &e, portMAX_DELAY);) {
        switch (e.what) {
        case HID_IN: hid_in(e.hid); break;
        case DISK_IN: disk_in(e.address); break;
        case DISK_OUT: disk_out(e.disk); break;
        case SERIAL_IN: serial_in(); break;
        }
    }
}
