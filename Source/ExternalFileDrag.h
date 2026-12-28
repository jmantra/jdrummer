/*
    ExternalFileDrag.h
    ==================

    Drags an exported MIDI file out of the plugin and into the host, and offers
    its path on the clipboard as a fallback.

    On Linux both jobs are done by LinuxFileDragSource rather than by JUCE,
    because JUCE's implementation deadlocks against Qt-based hosts such as
    Qtractor (see LinuxFileDragSource.h). Everywhere else this simply forwards
    to JUCE.
*/

#pragma once

#include "JuceHeader.h"

#if JUCE_LINUX
 #include "LinuxFileDragSource.h"
#endif

class ExternalFileDrag
{
public:
    // Puts the file's path on the system clipboard.
    void copyPathToClipboard(const juce::File& file)
    {
       #if JUCE_LINUX
        if (linuxSource->isAvailable())
        {
            linuxSource->setClipboardText(file.getFullPathName().toStdString());
            return;
        }
       #endif

        juce::SystemClipboard::copyTextToClipboard(file.getFullPathName());
    }

    // Starts dragging the file out of the plugin. Call this from a mouseDrag
    // handler, while the mouse button is still down. onFinished is called on the
    // message thread when the drag ends, whether or not the file was dropped.
    // Returns false (without calling onFinished) if the drag couldn't be started.
    bool start(juce::DragAndDropContainer& container, const juce::File& file, std::function<void()> onFinished)
    {
       #if JUCE_LINUX
        if (linuxSource->isAvailable())
        {
            // JUCE isn't running the drag, so show the "dragging" cursor ourselves.
            juce::Component::SafePointer<juce::Component> source(
                juce::Desktop::getInstance().getMainMouseSource().getComponentUnderMouse());
            const auto previousCursor = source != nullptr ? source->getMouseCursor() : juce::MouseCursor();

            const std::weak_ptr<int> weakAlive(alive);

            std::vector<LinuxFileDragSource::ExtraFormat> extraFormats;

            if (auto qtractorData = makeQtractorFileChannelData(file); ! qtractorData.empty())
                extraFormats.push_back({ "qtractor/file-channel", std::move(qtractorData) });

            const bool started = linuxSource->startDrag(file.getFullPathName().toStdString(), std::move(extraFormats),
                [weakAlive, source, previousCursor, onFinished]
                {
                    // Called on the drag thread: hop over to the message thread, and
                    // drop the notification if our owner has been deleted meanwhile.
                    juce::MessageManager::callAsync([weakAlive, source, previousCursor, onFinished]
                    {
                        if (source != nullptr)
                            source->setMouseCursor(previousCursor);

                        if (! weakAlive.expired() && onFinished)
                            onFinished();
                    });
                });

            if (started && source != nullptr)
                source->setMouseCursor(juce::MouseCursor::DraggingHandCursor);

            return started;
        }
       #endif

        return container.performExternalDragDropOfFiles({ file.getFullPathName() }, true, nullptr, std::move(onFinished));
    }

private:
   #if JUCE_LINUX
    // Qtractor only lets a MIDI file be dropped onto an existing track when the
    // drag says which part of the file to use, in the format of its own file
    // browser: an item count, then for each item a "track-channel" and the
    // NUL-terminated path (see qtractorFileChannelDrag in the Qtractor sources).
    // A plain file URI is only accepted on empty space, where it makes a new track.
    //
    // The track-channel is the track index for a format 1 file and the MIDI
    // channel for a format 0 file. Returns nothing if the file's notes aren't all
    // in one of those, since a single Qtractor clip couldn't hold them.
    static std::string makeQtractorFileChannelData(const juce::File& file)
    {
        juce::FileInputStream stream(file);
        juce::MidiFile midiFile;
        int format = 0;

        if (! stream.openedOk() || ! midiFile.readFrom(stream, false, &format))
            return {};

        juce::SortedSet<int> trackChannels;

        for (int track = 0; track < midiFile.getNumTracks(); ++track)
            for (const auto* event : *midiFile.getTrack(track))
                if (event->message.isNoteOn())
                    trackChannels.add(format == 0 ? event->message.getChannel() - 1 : track);

        if (trackChannels.size() != 1)
            return {};

        const auto path = file.getFullPathName().toStdString();
        const uint16_t header[] = { 1, (uint16_t) trackChannels.getFirst() };

        std::string data(reinterpret_cast<const char*>(header), sizeof(header));
        data.append(path.c_str(), path.size() + 1);
        return data;
    }

    juce::SharedResourcePointer<LinuxFileDragSource> linuxSource;
    std::shared_ptr<int> alive = std::make_shared<int>(0);
   #endif
};
