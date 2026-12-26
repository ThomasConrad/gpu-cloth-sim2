//! Device setup and small wgpu helpers.

/// A device and its queue.
pub struct Gpu {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    /// Opens the preferred adapter, compatible with `surface` if one is given.
    pub fn new(
        instance: &wgpu::Instance,
        surface: Option<&wgpu::Surface>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
            ..Default::default()
        }))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        Ok(Self {
            adapter,
            device,
            queue,
        })
    }

    /// An adapter with no window attached.
    pub fn headless() -> Result<Self, Box<dyn std::error::Error>> {
        let descriptor = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        Self::new(&wgpu::Instance::new(descriptor), None)
    }

    /// Binds whole buffers to consecutive bindings starting at 0.
    pub(crate) fn bind_group(
        &self,
        layout: &wgpu::BindGroupLayout,
        buffers: &[&wgpu::Buffer],
    ) -> wgpu::BindGroup {
        let entries: Vec<_> = buffers
            .iter()
            .enumerate()
            .map(|(binding, buffer)| wgpu::BindGroupEntry {
                binding: binding as u32,
                resource: buffer.as_entire_binding(),
            })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &entries,
        })
    }

    /// Waits for submitted work, then reads a `MAP_READ` buffer.
    ///
    /// # Panics
    /// If the device is lost or the buffer cannot be mapped.
    pub fn read_buffer<T>(&self, buffer: &wgpu::Buffer, read: impl FnOnce(&[u8]) -> T) -> T {
        buffer.map_async(wgpu::MapMode::Read, .., |result| {
            result.expect("failed to map readback buffer");
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("GPU device lost");
        let out = read(&buffer.get_mapped_range(..).expect("buffer is mapped"));
        buffer.unmap();
        out
    }
}
