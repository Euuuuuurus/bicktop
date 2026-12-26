use super::*;

impl LayoutBuilder {
    pub(super) fn default_size_block(&mut self) {
        let text_width = self.content_width;
        self.push_text(
            "默认尺寸",
            DipRect::new(self.x, self.y, text_width, LABEL_HEIGHT_DIP),
            SettingsTextStyle::Label,
        );
        let description_y = self.y + LABEL_HEIGHT_DIP + DESCRIPTION_GAP_DIP;
        self.push_text(
            "新建磁贴时使用的默认尺寸",
            DipRect::new(self.x, description_y, text_width, DESCRIPTION_HEIGHT_DIP),
            SettingsTextStyle::Description,
        );
        let button_width = 76.0;
        let button_gap = 8.0;
        let buttons_width = button_width * 4.0 + button_gap * 3.0;
        let buttons_x = (self.right - buttons_width).max(self.x);
        let buttons_y = description_y + DESCRIPTION_HEIGHT_DIP + CONTROL_DESCRIPTION_GAP_DIP;
        for (index, size) in [
            TileSize::Small,
            TileSize::Medium,
            TileSize::Wide,
            TileSize::Large,
        ]
        .into_iter()
        .enumerate()
        {
            self.push_control(
                SettingsControlId::DefaultTileSize(size),
                DipRect::new(
                    buttons_x + index as f32 * (button_width + button_gap),
                    buttons_y,
                    button_width,
                    CONTROL_HEIGHT_DIP,
                ),
            );
        }
        self.y = buttons_y + CONTROL_HEIGHT_DIP;
    }

    pub(super) fn right_button(&mut self, id: SettingsControlId, label: &'static str) {
        let width = 220.0_f32.min(self.content_width);
        let x = self.right - width;
        self.push_control(id, DipRect::new(x, self.y, width, CONTROL_HEIGHT_DIP));
        let _ = label;
        self.y += CONTROL_HEIGHT_DIP + 16.0;
    }
}
