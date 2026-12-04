"""netgd: PC side of the NetGD manager (netgd-mgr on the Dreamcast, HTTP/1.1 + JSON over the BBA).

API contract: docs/design/netgd-manager.md.  Standard library only.
Public modules: netgd.client (HTTP client), netgd.ops (image send, file copy), netgd.vmu (VMU saves),
netgd.launch (find / start netgd-mgr under dcload), netgd.cli (the `netgd` command).
"""

__version__ = "0.1.0"
API_VERSION = 1
DEFAULT_HOST = "192.168.10.2"
DEFAULT_PORT = 80
