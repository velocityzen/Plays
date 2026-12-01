//! Plays: textures whose memory is a DMA-BUF, as a video decoder or
//! encoder shares a frame's planes. Each is an image of one plane, laid out
//! as its DRM format modifier and pitch say, from an offset into the
//! buffer. An import asks the driver which memory types the buffer can be
//! bound as, and fails with an error rather than a panic. An export, made
//! with the linear modifier, hands out its buffer and layout.
//!
//! Before the GPU touches one, a command encoder acquires it from the queue
//! family outside Vulkan (`acquire_dma_buf`), and releases it after
//! (`release_dma_buf`), so what others wrote is seen and what it wrote is
//! seen by them. Its layout stays `GENERAL` throughout, as Blade keeps
//! every texture's.

use std::fmt;
use std::os::fd::{AsRawFd as _, BorrowedFd, FromRawFd as _, IntoRawFd as _, OwnedFd};

use ash::vk;

/// The DRM format modifier of a buffer laid out row after row.
pub const DRM_FORMAT_MOD_LINEAR: u64 = 0;

/// Where a plane's samples sit in a DMA-BUF: its DRM format modifier, the
/// byte its first row starts at, and the bytes from one row to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBufPlane {
    pub modifier: u64,
    pub offset: u64,
    pub pitch: u64,
}

/// A texture whose memory is a DMA-BUF: 2D, of one level and layer.
#[derive(Clone, Copy, Debug)]
pub struct DmaBufTextureDesc<'a> {
    pub name: &'a str,
    pub format: crate::TextureFormat,
    pub size: crate::Extent,
    pub usage: crate::TextureUsage,
}

/// A plane in a DMA-BUF to make a texture of.
#[derive(Clone, Copy, Debug)]
pub struct DmaBufImport<'a> {
    pub texture: DmaBufTextureDesc<'a>,
    pub fd: BorrowedFd<'a>,
    pub plane: DmaBufPlane,
}

/// A texture's memory as a DMA-BUF, and where its plane sits in it.
#[derive(Debug)]
pub struct DmaBufExport {
    pub fd: OwnedFd,
    pub plane: DmaBufPlane,
}

/// Why a DMA-BUF couldn't be made a texture of, or a texture's memory
/// couldn't be handed out as one.
#[derive(Clone, Debug)]
pub struct DmaBufError(String);

impl fmt::Display for DmaBufError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DmaBufError {}

fn failed(what: &str, result: vk::Result) -> DmaBufError {
    DmaBufError(format!("{what} failed: {result}"))
}

const DMA_BUF: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;

impl super::Context {
    /// Whether textures `desc` describes can be made of DMA-BUFs laid out
    /// with `modifier`: imported, if `import`, else exported.
    pub fn supports_dma_buf_format(
        &self,
        desc: &DmaBufTextureDesc,
        modifier: u64,
        import: bool,
    ) -> bool {
        self.dma_buf_format(desc, modifier, import).is_ok()
    }

    /// As `supports_dma_buf_format`, the error saying why not.
    fn dma_buf_format(
        &self,
        desc: &DmaBufTextureDesc,
        modifier: u64,
        import: bool,
    ) -> Result<(), DmaBufError> {
        self.dma_buf_device()?;
        let mut drm = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
            .drm_format_modifier(modifier)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let mut external_info =
            vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(DMA_BUF);
        let info = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(super::map_texture_format(desc.format))
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(super::resource::map_texture_usage(
                desc.usage,
                desc.format.aspects(),
            ))
            .push_next(&mut external_info)
            .push_next(&mut drm);
        let mut external = vk::ExternalImageFormatProperties::default();
        let result = {
            let mut properties = vk::ImageFormatProperties2::default().push_next(&mut external);
            // SAFETY: the info is complete, and the physical device the
            // device's.
            unsafe {
                self.instance
                    .get_physical_device_properties2
                    .get_physical_device_image_format_properties2(
                        self.physical_device,
                        &info,
                        &mut properties,
                    )
            }
        };
        let (wanted, verb) = if import {
            (vk::ExternalMemoryFeatureFlags::IMPORTABLE, "import")
        } else {
            (vk::ExternalMemoryFeatureFlags::EXPORTABLE, "export")
        };
        let features = external.external_memory_properties.external_memory_features;
        match result {
            Ok(()) if features.contains(wanted) => Ok(()),
            _ => Err(DmaBufError(format!(
                "{} can't {verb} {:?} images as DMA-BUFs laid out with modifier {modifier:#x}",
                self.device.device_information.device_name, desc.format
            ))),
        }
    }

    /// A texture of one plane of the DMA-BUF `desc.fd`, which it doesn't
    /// take: the buffer's file is duplicated, and the memory holds it till
    /// the texture is destroyed.
    pub fn import_dma_buf(&self, desc: &DmaBufImport) -> Result<super::Texture, DmaBufError> {
        let fds = self.dma_buf_device()?;
        self.dma_buf_format(&desc.texture, desc.plane.modifier, true)?;
        let fd = desc
            .fd
            .try_clone_to_owned()
            .map_err(|err| DmaBufError(format!("the DMA-BUF wasn't duplicated: {err}")))?;
        let known_size = dma_buf_size(&fd);
        if let Some(size) = known_size {
            plane_fits(desc, size)?;
        }
        let layouts = [vk::SubresourceLayout {
            offset: desc.plane.offset,
            size: 0,
            row_pitch: desc.plane.pitch,
            array_pitch: 0,
            depth_pitch: 0,
        }];
        let mut explicit = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
            .drm_format_modifier(desc.plane.modifier)
            .plane_layouts(&layouts);
        let raw = self.create_dma_buf_image(&desc.texture, &mut explicit)?;
        let destroy = |err| {
            // SAFETY: the image was made here and nothing else holds it.
            unsafe { self.device.core.destroy_image(raw, None) };
            err
        };

        let mut fd_properties = vk::MemoryFdPropertiesKHR::default();
        // SAFETY: `fd` is an open DMA-BUF, borrowed for the call.
        unsafe { fds.get_memory_fd_properties(DMA_BUF, fd.as_raw_fd(), &mut fd_properties) }
            .map_err(|err| destroy(failed("vkGetMemoryFdPropertiesKHR", err)))?;
        // SAFETY: the image is alive.
        let requirements = unsafe { self.device.core.get_image_memory_requirements(raw) };
        let types = requirements.memory_type_bits & fd_properties.memory_type_bits;
        if types == 0 {
            return Err(destroy(DmaBufError(format!(
                "the DMA-BUF can't be bound as the image's memory (types {:#b}, the image's {:#b})",
                fd_properties.memory_type_bits, requirements.memory_type_bits
            ))));
        }
        let size = known_size.unwrap_or(requirements.size);
        if size < requirements.size {
            return Err(destroy(DmaBufError(format!(
                "the DMA-BUF holds {size} bytes, the image needs {}",
                requirements.size
            ))));
        }
        let memory_type = types.trailing_zeros();
        let mut import = vk::ImportMemoryFdInfoKHR::default()
            .handle_type(DMA_BUF)
            .fd(fd.as_raw_fd());
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(raw);
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(size)
            .memory_type_index(memory_type)
            .push_next(&mut import)
            .push_next(&mut dedicated);
        // SAFETY: the info is complete, and the image alive.
        let memory = unsafe { self.device.core.allocate_memory(&info, None) }
            .map_err(|err| destroy(failed("importing the DMA-BUF", err)))?;
        // Vulkan owns the file now, closing it when the memory is freed.
        let _ = fd.into_raw_fd();
        self.bind_dma_buf_memory(raw, memory, memory_type, size, &desc.texture)
            .map_err(destroy)
    }

    /// A texture whose memory can be handed out as a DMA-BUF, linear, and
    /// that buffer and where its plane sits in it.
    pub fn export_dma_buf(
        &self,
        desc: &DmaBufTextureDesc,
    ) -> Result<(super::Texture, DmaBufExport), DmaBufError> {
        let fds = self.dma_buf_device()?;
        self.dma_buf_format(desc, DRM_FORMAT_MOD_LINEAR, false)?;
        let modifiers = [DRM_FORMAT_MOD_LINEAR];
        let mut list =
            vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(&modifiers);
        let raw = self.create_dma_buf_image(desc, &mut list)?;
        let destroy = |err| {
            // SAFETY: the image was made here and nothing else holds it.
            unsafe { self.device.core.destroy_image(raw, None) };
            err
        };

        // SAFETY: the image is alive.
        let requirements = unsafe { self.device.core.get_image_memory_requirements(raw) };
        let types =
            requirements.memory_type_bits & self.memory.lock().unwrap().valid_ash_memory_types;
        if types == 0 {
            return Err(destroy(DmaBufError(
                "no memory type can hold the image".into(),
            )));
        }
        let memory_type = types.trailing_zeros();
        let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(DMA_BUF);
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(raw);
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(memory_type)
            .push_next(&mut export)
            .push_next(&mut dedicated);
        // SAFETY: the info is complete, and the image alive.
        let memory = unsafe { self.device.core.allocate_memory(&info, None) }
            .map_err(|err| destroy(failed("allocating the DMA-BUF", err)))?;
        let texture = self
            .bind_dma_buf_memory(raw, memory, memory_type, requirements.size, desc)
            .map_err(destroy)?;
        let exported = self.exported(texture, memory, fds);
        exported.map(|export| (texture, export)).map_err(|err| {
            self.destroy_texture(texture);
            err
        })
    }

    /// `texture`'s memory as a DMA-BUF, and where its plane sits in it.
    fn exported(
        &self,
        texture: super::Texture,
        memory: vk::DeviceMemory,
        fds: &ash::khr::external_memory_fd::Device,
    ) -> Result<DmaBufExport, DmaBufError> {
        let modifiers = self
            .device
            .image_drm_format_modifier
            .as_ref()
            .ok_or_else(|| DmaBufError("the driver has no DRM format modifiers".into()))?;
        let info = vk::MemoryGetFdInfoKHR::default()
            .memory(memory)
            .handle_type(DMA_BUF);
        // SAFETY: the memory was allocated to be exported as a DMA-BUF.
        let fd =
            unsafe { fds.get_memory_fd(&info) }.map_err(|err| failed("vkGetMemoryFdKHR", err))?;
        // SAFETY: a new file the call handed over, owned here.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let mut properties = vk::ImageDrmFormatModifierPropertiesEXT::default();
        // SAFETY: the image was made with a modifier list.
        unsafe { modifiers.get_image_drm_format_modifier_properties(texture.raw, &mut properties) }
            .map_err(|err| failed("vkGetImageDrmFormatModifierPropertiesEXT", err))?;
        let subresource = vk::ImageSubresource {
            aspect_mask: vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
            mip_level: 0,
            array_layer: 0,
        };
        // SAFETY: the image has one memory plane, its first.
        let layout = unsafe {
            self.device
                .core
                .get_image_subresource_layout(texture.raw, subresource)
        };
        Ok(DmaBufExport {
            fd,
            plane: DmaBufPlane {
                modifier: properties.drm_format_modifier,
                offset: layout.offset,
                pitch: layout.row_pitch,
            },
        })
    }

    fn dma_buf_device(&self) -> Result<&ash::khr::external_memory_fd::Device, DmaBufError> {
        match (
            &self.device.external_memory,
            &self.device.image_drm_format_modifier,
        ) {
            (Some(fds), Some(_)) => Ok(fds),
            _ => Err(DmaBufError(format!(
                "{} can't make images of DMA-BUFs",
                self.device.device_information.device_name
            ))),
        }
    }

    /// A 2D image of one level, laid out by a DRM format modifier, its
    /// memory a DMA-BUF: the modifier and layout as `modifier` says.
    fn create_dma_buf_image(
        &self,
        desc: &DmaBufTextureDesc,
        modifier: &mut dyn vk::ExtendsImageCreateInfo,
    ) -> Result<vk::Image, DmaBufError> {
        let DmaBufTextureDesc {
            format,
            size,
            usage,
            ..
        } = *desc;
        let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(DMA_BUF);
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(super::map_texture_format(format))
            .extent(vk::Extent3D {
                width: size.width,
                height: size.height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(super::resource::map_texture_usage(usage, format.aspects()))
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .push_next(&mut external)
            .push_next(modifier);
        // SAFETY: the info is complete.
        unsafe { self.device.core.create_image(&info, None) }
            .map_err(|err| failed(&format!("making a {format:?} image of a DMA-BUF"), err))
    }

    /// `raw` bound to `memory`, all of it a DMA-BUF of `size` bytes, which
    /// the texture made then frees when it's destroyed.
    fn bind_dma_buf_memory(
        &self,
        raw: vk::Image,
        memory: vk::DeviceMemory,
        memory_type: u32,
        size: u64,
        desc: &DmaBufTextureDesc,
    ) -> Result<super::Texture, DmaBufError> {
        // SAFETY: the memory was allocated for the image, dedicated to it.
        if let Err(err) = unsafe { self.device.core.bind_image_memory(raw, memory, 0) } {
            // SAFETY: the memory is bound to nothing.
            unsafe { self.device.core.free_memory(memory, None) };
            return Err(failed("binding the DMA-BUF", err));
        }
        if !desc.name.is_empty() {
            self.set_object_name(raw, desc.name);
        }
        // SAFETY: the instance and device are alive.
        let properties = unsafe {
            self.instance
                .core
                .get_physical_device_memory_properties(self.physical_device)
        };
        let flags = properties.memory_types[memory_type as usize].property_flags;
        let mut manager = self.memory.lock().unwrap();
        // SAFETY: the memory is a whole allocation, handed to the allocator
        // to free with the texture.
        let block = unsafe {
            manager.allocator.import_memory(
                memory,
                memory_type,
                gpu_alloc_ash::memory_properties_from_ash(flags),
                0,
                size,
            )
        };
        Ok(super::Texture {
            raw,
            memory_handle: manager.slab.insert(block),
            target_size: [desc.size.width as u16, desc.size.height as u16],
            format: desc.format,
            external: None,
        })
    }
}

/// How many bytes `fd`, a DMA-BUF, holds, if it says.
/// Whether the plane `desc` lays out is in a DMA-BUF `size` bytes long: it
/// starts in it, and a linear one's rows, each as long as its samples, end
/// in it.
fn plane_fits(desc: &DmaBufImport, size: u64) -> Result<(), DmaBufError> {
    let (plane, texture) = (&desc.plane, &desc.texture);
    let row = u64::from(texture.size.width) * u64::from(texture.format.block_info().size);
    let end = if plane.modifier == DRM_FORMAT_MOD_LINEAR {
        if plane.pitch < row {
            return Err(DmaBufError(format!(
                "a row is {row} bytes, more than the pitch, {}",
                plane.pitch
            )));
        }
        plane
            .pitch
            .checked_mul(u64::from(texture.size.height.saturating_sub(1)))
            .and_then(|rows| rows.checked_add(plane.offset))
            .and_then(|last| last.checked_add(row))
    } else {
        plane.offset.checked_add(1)
    };
    match end {
        Some(end) if end <= size => Ok(()),
        _ => Err(DmaBufError(format!(
            "the plane at {} of a pitch of {} isn't in the DMA-BUF's {size} bytes",
            plane.offset, plane.pitch
        ))),
    }
}

fn dma_buf_size(fd: &OwnedFd) -> Option<u64> {
    use std::io::Seek as _;
    let mut file = std::fs::File::from(fd.try_clone().ok()?);
    let size = file.seek(std::io::SeekFrom::End(0)).ok()?;
    (size > 0).then_some(size)
}

impl super::CommandEncoder {
    /// Take `texture`, a DMA-BUF's, from outside Vulkan, seeing what was
    /// written into it there.
    pub fn acquire_dma_buf(&mut self, texture: super::Texture) {
        let device = &self.device;
        self.hand_over(
            texture,
            (device.foreign_queue_family, device.queue_family_index),
            (
                vk::AccessFlags::empty(),
                vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE,
            ),
        );
    }

    /// Hand `texture`, a DMA-BUF's, back outside Vulkan, with what was
    /// written into it here.
    pub fn release_dma_buf(&mut self, texture: super::Texture) {
        let device = &self.device;
        self.hand_over(
            texture,
            (device.queue_family_index, device.foreign_queue_family),
            (vk::AccessFlags::MEMORY_WRITE, vk::AccessFlags::empty()),
        );
    }

    fn hand_over(
        &mut self,
        texture: super::Texture,
        (from, to): (u32, u32),
        (src_access_mask, dst_access_mask): (vk::AccessFlags, vk::AccessFlags),
    ) {
        let barrier = vk::ImageMemoryBarrier {
            src_access_mask,
            dst_access_mask,
            old_layout: vk::ImageLayout::GENERAL,
            new_layout: vk::ImageLayout::GENERAL,
            src_queue_family_index: from,
            dst_queue_family_index: to,
            image: texture.raw,
            subresource_range: vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            },
            ..Default::default()
        };
        // SAFETY: the command buffer is recording, outside a pass.
        unsafe {
            self.device.core.cmd_pipeline_barrier(
                self.buffers[0].raw,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier],
            );
        }
    }
}
