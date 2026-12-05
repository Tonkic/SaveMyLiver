"""Read-only beta.56 NativeReader channel backed by SaveMyLiver's RustDesk control."""


class DualPcCaptureChannel:
    def __init__(self, control, peer_id):
        if not peer_id or not control.adapter.read_only:
            raise ValueError("capture channel requires a peer and read-only control")
        self.control = control
        self.peer_id = peer_id
        self.session = control.adapter.actual_session
        if not self.fresh():
            raise RuntimeError("RustDesk session is not connected")

    def fresh(self):
        return bool(self.session and self.control.connected and self.control.peer_id == self.peer_id
                    and self.control.adapter.actual_session == self.session)

    @property
    def state(self):
        return {"capture_connected": self.fresh(), "armed": False, "box": {"connected": False}}

    def request(self, op, **values):
        if op != "state" or values:
            raise RuntimeError(f"unsupported read-only channel operation: {op}")
        return self.state

    def frame(self):
        if not self.fresh():
            raise RuntimeError("RustDesk peer or session changed")
        self.control.wait_for_new_frame(self.control.frame_generation)
        image, _ = self.control.capture_image()
        if not self.fresh() or image.size != self.control.expected_size:
            raise RuntimeError("RustDesk identity or frame geometry changed")
        width, height = image.size
        return ({"width": width, "height": height, "stride": width * 3, "format": "RGB3",
                 "sequence": self.control.frame_generation}, image.tobytes("raw", "BGR"))
