use super::*;

impl<'a> Painter<'a> {
    /// Renders the foreground optical overlay over the live system compositor
    /// backdrop. No captured wallpaper or background image is drawn here: the
    /// live window behind Start shows through the premultiplied alpha surface.
    pub(super) fn draw_system_material_surface(
        &self,
        model: &RenderModel<'_>,
        width: f32,
        height: f32,
    ) -> Result<(), String> {
        let bounds = rect(0.0, 0.0, width, height);
        match model.settings.background_effect {
            BackgroundEffect::Liquid => self.draw_liquid_glass_overlay(model, bounds),
            _ => self.draw_acrylic_overlay(model, bounds),
        }
    }

    fn draw_acrylic_overlay(
        &self,
        model: &RenderModel<'_>,
        bounds: D2D_RECT_F,
    ) -> Result<(), String> {
        let rgb = model.settings.tint_color.channels();
        let alpha = (1.0 - model.settings.background_transparency).clamp(0.0, 1.0);
        let wash = D2D1_COLOR_F {
            r: f32::from(rgb[0]) / 255.0,
            g: f32::from(rgb[1]) / 255.0,
            b: f32::from(rgb[2]) / 255.0,
            a: alpha,
        };
        // SAFETY: Target and solid brush are live on the UI thread.
        unsafe {
            self.solid.SetColor(&wash);
            self.target.FillRectangle(&bounds, &self.solid);
        }
        let radius = if model.settings.start_fullscreen {
            0.0
        } else {
            self.px(model.settings.panel_radius_dip.max(0.0))
        };
        if radius > 0.5 {
            let stroke = self.px(1.0).max(1.0);
            let inset = stroke * 0.5;
            self.round_rect(
                rect(
                    bounds.left + inset,
                    bounds.top + inset,
                    bounds.right - inset,
                    bounds.bottom - inset,
                ),
                (radius - inset).max(0.0),
                fade(TEXT_PRIMARY, 0.0),
                fade(TEXT_PRIMARY, 0.14),
                stroke,
            );
        }
        Ok(())
    }

    /// Styles floating sub-panels (Search flyout, Power menu, Tile folder drawer)
    /// to harmonize with the active background effect.
    pub(super) fn draw_panel_material_surface(
        &self,
        model: &RenderModel<'_>,
        bounds: D2D_RECT_F,
        corner_radius_px: f32,
    ) -> Result<(), String> {
        let effect = if model.settings.run_mode == bicktop_core::RunMode::Desktop {
            BackgroundEffect::Custom
        } else {
            model.settings.background_effect
        };
        match effect {
            BackgroundEffect::Liquid => {
                let rgb = model.settings.glass_tint_color.channels();
                let radius = self.px(model.settings.liquid_glass_radius_dip.min(18.0));
                let tint = D2D1_COLOR_F {
                    r: f32::from(rgb[0]) / 255.0,
                    g: f32::from(rgb[1]) / 255.0,
                    b: f32::from(rgb[2]) / 255.0,
                    a: (model.settings.glass_tint_opacity * 0.45 + 0.14).clamp(0.14, 0.46),
                };
                self.round_rect(bounds, radius, tint, fade(TEXT_PRIMARY, 0.0), 0.0);
                let sheen = diagonal_gradient_brush(
                    self.target,
                    &[
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: self.faded(D2D1_COLOR_F {
                                r: 1.0,
                                g: 1.0,
                                b: 1.0,
                                a: 0.22,
                            }),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 0.35,
                            color: self.faded(D2D1_COLOR_F {
                                r: 0.90,
                                g: 0.96,
                                b: 1.0,
                                a: 0.04,
                            }),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: self.faded(D2D1_COLOR_F {
                                r: 0.72,
                                g: 0.88,
                                b: 1.0,
                                a: 0.10,
                            }),
                        },
                    ],
                    bounds,
                )?;
                let rounded = D2D1_ROUNDED_RECT {
                    rect: bounds,
                    radiusX: radius,
                    radiusY: radius,
                };
                unsafe {
                    self.target.FillRoundedRectangle(&rounded, &sheen);
                }
                self.stroke_rounded_with_diagonal(
                    bounds,
                    radius,
                    self.px(1.25).max(1.0),
                    &[
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: self.faded(D2D1_COLOR_F {
                                r: 1.0,
                                g: 1.0,
                                b: 1.0,
                                a: 0.74,
                            }),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 0.5,
                            color: self.faded(D2D1_COLOR_F {
                                r: 0.78,
                                g: 0.93,
                                b: 1.0,
                                a: 0.28,
                            }),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: self.faded(D2D1_COLOR_F {
                                r: 0.94,
                                g: 0.84,
                                b: 1.0,
                                a: 0.42,
                            }),
                        },
                    ],
                )
            }
            BackgroundEffect::Acrylic => {
                let rgb = model.settings.tint_color.channels();
                let alpha = (1.0 - model.settings.background_transparency).clamp(0.32, 0.88);
                let fill = D2D1_COLOR_F {
                    r: f32::from(rgb[0]) / 255.0,
                    g: f32::from(rgb[1]) / 255.0,
                    b: f32::from(rgb[2]) / 255.0,
                    a: alpha,
                };
                let radius = self
                    .px(model.settings.panel_radius_dip.min(14.0))
                    .max(corner_radius_px * 0.5);
                self.round_rect(
                    bounds,
                    radius,
                    fill,
                    fade(TEXT_PRIMARY, 0.18),
                    self.px(1.0).max(1.0),
                );
                Ok(())
            }
            BackgroundEffect::Custom => {
                let rgb = model.settings.background_solid_color.channels();
                let fill = color(
                    rgb[0].saturating_add(14),
                    rgb[1].saturating_add(14),
                    rgb[2].saturating_add(16),
                );
                self.round_rect(
                    bounds,
                    corner_radius_px,
                    fade(fill, 0.96),
                    fade(NAV_OUTLINE, 0.92),
                    self.px(1.0).max(1.0),
                );
                Ok(())
            }
        }
    }

    fn draw_liquid_glass_overlay(
        &self,
        model: &RenderModel<'_>,
        bounds: D2D_RECT_F,
    ) -> Result<(), String> {
        let rgb = model.settings.glass_tint_color.channels();
        // Keep interior crystal clear; tint subtly tints the glass volume.
        let tint_alpha = (model.settings.glass_tint_opacity * 0.38).clamp(0.0, 0.45);
        let radius = self.px(bicktop_core::DEFAULT_LIQUID_GLASS_RADIUS_DIP);
        let strength = model.settings.refraction_strength.clamp(0.25, 2.0);
        let wash = D2D1_COLOR_F {
            r: f32::from(rgb[0]) / 255.0,
            g: f32::from(rgb[1]) / 255.0,
            b: f32::from(rgb[2]) / 255.0,
            a: tint_alpha,
        };
        unsafe {
            self.solid.SetColor(&wash);
            self.target.FillRectangle(&bounds, &self.solid);
        }

        // Top-left overhead specular sheen + bottom-right cool bounce reflection.
        let sheen_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: self.faded(D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: (0.18 * strength).min(0.28),
                }),
            },
            D2D1_GRADIENT_STOP {
                position: 0.22,
                color: self.faded(D2D1_COLOR_F {
                    r: 0.92,
                    g: 0.98,
                    b: 1.0,
                    a: 0.03,
                }),
            },
            D2D1_GRADIENT_STOP {
                position: 0.72,
                color: self.faded(D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: self.faded(D2D1_COLOR_F {
                    r: 0.80,
                    g: 0.93,
                    b: 1.0,
                    a: (0.09 * strength).min(0.16),
                }),
            },
        ];
        let sheen_brush = diagonal_gradient_brush(self.target, &sheen_stops, bounds)?;
        unsafe {
            self.target.FillRectangle(&bounds, &sheen_brush);
        }

        // Curved bezel dispersion fringe (cool cyan top-left, warm rose-lavender bottom-right).
        let glow_width = self.px(8.0).max(3.0);
        self.stroke_rounded_with_diagonal(
            bounds,
            radius,
            glow_width,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: self.faded(D2D1_COLOR_F {
                        r: 0.62,
                        g: 0.91,
                        b: 1.0,
                        a: (0.18 * strength).min(0.30),
                    }),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.45,
                    color: self.faded(D2D1_COLOR_F {
                        r: 0.90,
                        g: 0.96,
                        b: 1.0,
                        a: 0.02,
                    }),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: self.faded(D2D1_COLOR_F {
                        r: 0.95,
                        g: 0.78,
                        b: 1.0,
                        a: (0.15 * strength).min(0.24),
                    }),
                },
            ],
        )?;

        // Crisp 1.25 DIP outer specular rim crest along the rounded glass edge.
        let rim_width = self.px(1.25).max(1.0);
        self.stroke_rounded_with_diagonal(
            bounds,
            radius,
            rim_width,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: self.faded(D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: (0.82 * strength).min(0.95),
                    }),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.30,
                    color: self.faded(D2D1_COLOR_F {
                        r: 0.78,
                        g: 0.94,
                        b: 1.0,
                        a: (0.34 * strength).min(0.50),
                    }),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.68,
                    color: self.faded(D2D1_COLOR_F {
                        r: 0.94,
                        g: 0.80,
                        b: 1.0,
                        a: (0.22 * strength).min(0.36),
                    }),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: self.faded(D2D1_COLOR_F {
                        r: 0.88,
                        g: 0.95,
                        b: 1.0,
                        a: (0.48 * strength).min(0.68),
                    }),
                },
            ],
        )
    }

    fn stroke_rounded_with_diagonal(
        &self,
        bounds: D2D_RECT_F,
        radius: f32,
        stroke_width: f32,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<(), String> {
        let brush = diagonal_gradient_brush(self.target, stops, bounds)?;
        let inset = stroke_width * 0.5;
        let rounded = D2D1_ROUNDED_RECT {
            rect: rect(
                bounds.left + inset,
                bounds.top + inset,
                bounds.right - inset,
                bounds.bottom - inset,
            ),
            radiusX: (radius - inset).max(0.0),
            radiusY: (radius - inset).max(0.0),
        };
        // SAFETY: Target and brush share this UI-thread frame lifetime.
        unsafe {
            self.target.DrawRoundedRectangle(
                &rounded,
                &brush,
                stroke_width,
                None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
            );
        }
        Ok(())
    }
}

fn diagonal_gradient_brush(
    target: &ID2D1RenderTarget,
    stops: &[D2D1_GRADIENT_STOP],
    bounds: D2D_RECT_F,
) -> Result<ID2D1LinearGradientBrush, String> {
    // SAFETY: Stops are contiguous and target is live on the UI thread.
    let collection = unsafe {
        target.CreateGradientStopCollection(stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
    }
    .map_err(|error| format!("创建玻璃渐变停靠点失败：{error}"))?;
    let properties = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2 {
            x: bounds.left,
            y: bounds.top,
        },
        endPoint: Vector2 {
            x: bounds.right.max(bounds.left + 1.0),
            y: bounds.bottom.max(bounds.top + 1.0),
        },
    };
    // SAFETY: Properties are initialized and collection outlives this call.
    unsafe { target.CreateLinearGradientBrush(&properties, None, &collection) }
        .map_err(|error| format!("创建玻璃渐变画刷失败：{error}"))
}
