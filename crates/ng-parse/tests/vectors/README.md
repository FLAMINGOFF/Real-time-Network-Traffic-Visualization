# IETF interoperability vectors

Each file holds the 1200-byte protected client Initial datagram published in Appendix A.2 of the indicated RFC. Both contain a ClientHello with the server name `example.com`. The vector tests also change one tag byte and verify that the observation is rejected.

- QUIC v1 uses [RFC 9001 Appendix A.2](https://www.rfc-editor.org/rfc/rfc9001.html#appendix-A.2).
- QUIC v2 uses [RFC 9369 Appendix A.2](https://www.rfc-editor.org/rfc/rfc9369.html#appendix-A.2).

The RFC examples are by their respective contributors and subject to the copyright and license notices in those RFCs. They contain synthetic protocol data.
