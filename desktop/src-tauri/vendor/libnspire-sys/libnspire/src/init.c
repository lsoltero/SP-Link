/*
    This file is part of libnspire.

    libnspire is free software: you can redistribute it and/or modify
    it under the terms of the GNU General Public License as published by
    the Free Software Foundation, either version 3 of the License, or
    (at your option) any later version.

    libnspire is distributed in the hope that it will be useful,
    but WITHOUT ANY WARRANTY; without even the implied warranty of
    MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
    GNU General Public License for more details.

    You should have received a copy of the GNU General Public License
    along with libnspire.  If not, see <http://www.gnu.org/licenses/>.
*/

#include <stdlib.h>
#include <string.h>

#include "packet.h"
#include "error.h"
#include "usb.h"

int nspire_init(nspire_handle_t **ptr, libusb_device_handle *dev, bool is_cx2) {
	int ret;
	struct packet p;
	nspire_handle_t *h = malloc(sizeof(*h));

	if (!h)
		return -NSPIRE_ERR_NOMEM;

	if ( (ret = usb_init()) )
		goto error;

	h->is_cx2 = is_cx2;
	h->cx2_pending_count = 0;
	if ( (ret = usb_get_device(&h->device, dev)) ) {
		goto error;
	}

	h->host_addr = 0x6400;
	h->device_addr = 0x6401;
	h->host_sid = 0x4003;
	h->device_sid = 0x4003;
	h->connected = 0;
	h->seq = 1;
	h->cx2_handshake_complete = false;

	if (!h->is_cx2) {
		// Wait for an address request
		// SP-Link: the calculator sends it when its USB link comes up. On Windows
		// libusb cannot restart the link (see SP-LINK.md), so the first one may have
		// gone unheard: wait for a repeat too, two reads of NSP_TIMEOUT (10 s).
		int tries = 2;
		while ( (ret = packet_recv(h, NULL)) == -NSPIRE_ERR_TIMEOUT && --tries )
			;
		if (ret)
			goto error_free_usb;
	}

	p = packet_new(h);
	packet_set_data(p, 0x64, 0x01, 0xFF, 0x00);
	if ( (ret = packet_send(h, p)) )
		goto error_free_usb;

	h->host_sid = 0x8000;

	*ptr = h;

	return NSPIRE_ERR_SUCCESS;

error_free_usb:
	usb_free_device(&h->device);
error:
	free(h);
	return ret;
}

void nspire_free(nspire_handle_t *ptr) {
	for (int i = 0; i < ptr->cx2_pending_count; i++)
		free(ptr->cx2_pending[i]);
	usb_free_device(&ptr->device);
	free(ptr);
}
