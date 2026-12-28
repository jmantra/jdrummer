/*
    LinuxFileDragSource.h
    =====================

    Drags a file out of the plugin window and into the host (or any other X11
    application) on Linux.

    Why not juce::DragAndDropContainer::performExternalDragDropOfFiles()?

    A plugin shares the host's GUI thread, and JUCE answers the drop target's
    request for the dragged data on that thread. Qt-based hosts such as Qtractor
    fetch that data with a blocking call made from the very same thread, so JUCE
    can never reply: the host freezes until Qt's 5 second timeout expires and
    then refuses the drop. juce::SystemClipboard has the same problem whenever
    the host reads a clipboard that the plugin owns.

    This class speaks the XDND protocol from a worker thread over its own X
    server connection, exactly as a separate application (e.g. a file manager)
    would. Requests are therefore answered promptly whatever the GUI thread is
    doing.
*/

#pragma once

#if defined(__linux__)

#include <functional>
#include <memory>
#include <string>
#include <vector>

class LinuxFileDragSource
{
public:
    LinuxFileDragSource();
    ~LinuxFileDragSource();

    // False if the X server couldn't be reached; callers should fall back to JUCE.
    bool isAvailable() const noexcept;

    // Application-specific data offered to the drop target alongside the file's URI.
    struct ExtraFormat
    {
        std::string mimeType;
        std::string data;
    };

    // Starts dragging the file at absolutePath. A mouse button must currently be
    // held down: the drag follows the pointer and ends when the button is released.
    // At most two extraFormats are offered (XDND announces three types up front).
    // onFinished is called on the worker thread once the drag is over, whether the
    // file was dropped or not. Returns false if a drag is already in progress.
    bool startDrag(const std::string& absolutePath, std::vector<ExtraFormat> extraFormats,
                   std::function<void()> onFinished);

    // Makes utf8Text the content of the system clipboard.
    void setClipboardText(const std::string& utf8Text);

private:
    struct Impl;
    std::unique_ptr<Impl> impl;

    LinuxFileDragSource(const LinuxFileDragSource&) = delete;
    LinuxFileDragSource& operator=(const LinuxFileDragSource&) = delete;
};

#endif
