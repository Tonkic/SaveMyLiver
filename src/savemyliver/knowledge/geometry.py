"""Native pixel regions; usable without the catalog or its dependencies."""

from dataclasses import dataclass


@dataclass(frozen=True)
class CropRegion:
    x: int
    y: int
    width: int
    height: int

    def validate(self, source_size: tuple[int, int]) -> None:
        source_width, source_height = source_size
        if self.x < 0 or self.y < 0 or self.width <= 0 or self.height <= 0:
            raise ValueError("crop coordinates and dimensions must be positive")
        if self.x + self.width > source_width or self.y + self.height > source_height:
            raise ValueError("crop is outside source image")

    @property
    def box(self) -> tuple[int, int, int, int]:
        return (self.x, self.y, self.x + self.width, self.y + self.height)
