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

#ifndef _HANDLE_H
#define _HANDLE_H

#include <stdbool.h>
#include <inttypes.h>

#include "api/handle.h"
#include "usb.h"

struct nspire_handle {
	usb_device_t device;

	uint16_t host_addr, device_addr;
	uint16_t host_sid, device_sid;
	uint8_t seq, connected;

	bool is_cx2;
	bool cx2_handshake_complete;

	/* SP-Link: stream data from a CX II that arrived while packet_send_cx2 was waiting for
	   its ack, kept for the next packet_recv_cx2 (cx2.cpp) instead of lost. */
#define CX2_PENDING_MAX 8
	void *cx2_pending[CX2_PENDING_MAX];
	int cx2_pending_size[CX2_PENDING_MAX];
	int cx2_pending_count;
};

#endif
