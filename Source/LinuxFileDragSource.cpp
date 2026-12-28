/*
    LinuxFileDragSource.cpp
    =======================

    XDND drag source and clipboard owner running on its own thread and X server
    connection. See LinuxFileDragSource.h for why this exists.

    Protocol reference: https://www.freedesktop.org/wiki/Specifications/XDND/
*/

#include "LinuxFileDragSource.h"

#if defined(__linux__)

#include <xcb/xcb.h>

#include <poll.h>
#include <sys/eventfd.h>
#include <unistd.h>

#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <mutex>
#include <thread>

namespace
{
    using Clock = std::chrono::steady_clock;

    constexpr uint32_t xdndVersion = 5;

    // How often the pointer is sampled while a drag is in progress.
    constexpr int dragPollIntervalMs = 10;

    // After the button is released: how long to wait for the target to say
    // whether it accepts the final pointer position.
    constexpr auto statusTimeout = std::chrono::seconds(2);

    // After dropping: how long to wait for the target to report that it is done.
    constexpr auto finishedTimeout = std::chrono::seconds(10);

    constexpr uint16_t anyMouseButton = XCB_KEY_BUT_MASK_BUTTON_1
                                      | XCB_KEY_BUT_MASK_BUTTON_2
                                      | XCB_KEY_BUT_MASK_BUTTON_3;

    constexpr int32_t noPosition = INT32_MIN;

    // XdndEnter has room for three types: the URI list plus this many extras.
    constexpr size_t maxExtraFormats = 2;

    std::string makeFileUri(const std::string& path)
    {
        static const char hex[] = "0123456789ABCDEF";
        std::string uri = "file://";

        for (const char character : path)
        {
            const auto c = static_cast<unsigned char>(character);
            const bool unreserved = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9')
                                  || c == '/' || c == '-' || c == '_' || c == '.' || c == '~';

            if (unreserved)
            {
                uri += (char) c;
            }
            else
            {
                uri += '%';
                uri += hex[c >> 4];
                uri += hex[c & 15];
            }
        }

        return uri;
    }
}

struct LinuxFileDragSource::Impl
{
    //==========================================================================
    // Shared between the calling thread and the worker thread

    std::mutex requestLock;
    bool dragRequested = false, clipboardRequested = false;
    std::string requestedUriList, requestedClipboardText;
    std::vector<ExtraFormat> requestedExtraFormats;
    std::function<void()> requestedOnFinished;

    std::atomic<bool> usable { false }, dragActive { false }, shouldExit { false };
    int wakeFd = -1;
    std::thread thread;

    //==========================================================================
    // Used only by the worker thread once it is running

    xcb_connection_t* connection = nullptr;
    xcb_window_t root = XCB_NONE, window = XCB_NONE;

    struct
    {
        xcb_atom_t aware, selection, enter, position, status, leave, drop, finished, actionCopy,
                   uriList, targets, clipboard, utf8String, text, textPlain, textPlainUtf8;
    } atoms {};

    enum class Phase { idle, dragging, releasing, waitingForFinished };
    Phase phase = Phase::idle;

    struct OfferedFormat
    {
        xcb_atom_t type;
        std::string data;
    };

    std::string uriList, clipboardText;
    std::vector<OfferedFormat> extraFormats;
    std::function<void()> onFinished;

    xcb_window_t target = XCB_NONE;
    uint32_t targetVersion = 0;
    bool awaitingStatus = false, targetAccepts = false;
    int32_t pointerX = 0, pointerY = 0, sentX = noPosition, sentY = noPosition;
    Clock::time_point deadline;

    //==========================================================================
    bool open()
    {
        int screenNumber = 0;
        connection = xcb_connect(nullptr, &screenNumber);

        if (xcb_connection_has_error(connection))
            return false;

        auto screens = xcb_setup_roots_iterator(xcb_get_setup(connection));

        for (int i = 0; i < screenNumber && screens.rem > 0; ++i)
            xcb_screen_next(&screens);

        if (screens.rem == 0)
            return false;

        root = screens.data->root;

        // Never mapped: it only exists to own selections and to receive the target's replies.
        window = xcb_generate_id(connection);
        xcb_create_window(connection, XCB_COPY_FROM_PARENT, window, root, 0, 0, 1, 1, 0,
                          XCB_WINDOW_CLASS_INPUT_OUTPUT, XCB_COPY_FROM_PARENT, 0, nullptr);

        const struct { xcb_atom_t& atom; const char* name; } names[] =
        {
            { atoms.aware,         "XdndAware" },
            { atoms.selection,     "XdndSelection" },
            { atoms.enter,         "XdndEnter" },
            { atoms.position,      "XdndPosition" },
            { atoms.status,        "XdndStatus" },
            { atoms.leave,         "XdndLeave" },
            { atoms.drop,          "XdndDrop" },
            { atoms.finished,      "XdndFinished" },
            { atoms.actionCopy,    "XdndActionCopy" },
            { atoms.uriList,       "text/uri-list" },
            { atoms.targets,       "TARGETS" },
            { atoms.clipboard,     "CLIPBOARD" },
            { atoms.utf8String,    "UTF8_STRING" },
            { atoms.text,          "TEXT" },
            { atoms.textPlain,     "text/plain" },
            { atoms.textPlainUtf8, "text/plain;charset=utf-8" }
        };

        constexpr size_t numNames = sizeof(names) / sizeof(names[0]);
        xcb_intern_atom_cookie_t cookies[numNames];

        for (size_t i = 0; i < numNames; ++i)
            cookies[i] = xcb_intern_atom(connection, 0, (uint16_t) std::char_traits<char>::length(names[i].name), names[i].name);

        bool ok = true;

        for (size_t i = 0; i < numNames; ++i)
        {
            auto* reply = xcb_intern_atom_reply(connection, cookies[i], nullptr);
            names[i].atom = reply != nullptr ? reply->atom : (xcb_atom_t) XCB_ATOM_NONE;
            ok = ok && names[i].atom != XCB_ATOM_NONE;
            std::free(reply);
        }

        wakeFd = eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC);

        return ok && wakeFd >= 0 && ! xcb_connection_has_error(connection);
    }

    void close()
    {
        if (connection != nullptr)
            xcb_disconnect(connection);   // also destroys our window

        if (wakeFd >= 0)
            ::close(wakeFd);
    }

    void wake()
    {
        const uint64_t one = 1;
        const auto ignored = ::write(wakeFd, &one, sizeof(one));
        (void) ignored;
    }

    //==========================================================================
    void run()
    {
        const int xFd = xcb_get_file_descriptor(connection);

        while (! shouldExit.load())
        {
            takeRequests();
            dispatchPendingEvents();

            if (phase != Phase::idle)
            {
                updateDrag();
                dispatchPendingEvents();   // waiting for replies may have queued more events
            }

            xcb_flush(connection);

            if (xcb_connection_has_error(connection))
                break;

            pollfd fds[] = { { xFd, POLLIN, 0 }, { wakeFd, POLLIN, 0 } };
            poll(fds, 2, phase == Phase::idle ? -1 : dragPollIntervalMs);

            uint64_t counter = 0;
            const auto ignored = ::read(wakeFd, &counter, sizeof(counter));
            (void) ignored;
        }

        usable = false;

        if (phase != Phase::idle)
        {
            sendLeave();
            xcb_flush(connection);

            // If we're being destroyed nobody is left to notify; otherwise the X
            // connection broke and the caller still needs to hear that the drag is over.
            if (shouldExit.load())
                onFinished = nullptr;

            finishDrag();
        }
    }

    void takeRequests()
    {
        const std::lock_guard<std::mutex> lock(requestLock);

        if (clipboardRequested)
        {
            clipboardRequested = false;
            clipboardText = std::move(requestedClipboardText);

            xcb_set_selection_owner(connection, window, atoms.clipboard, XCB_CURRENT_TIME);
            xcb_set_selection_owner(connection, window, XCB_ATOM_PRIMARY, XCB_CURRENT_TIME);
        }

        if (dragRequested)
        {
            dragRequested = false;
            uriList = std::move(requestedUriList);
            onFinished = std::move(requestedOnFinished);
            extraFormats.clear();

            for (const auto& format : requestedExtraFormats)
            {
                auto* reply = xcb_intern_atom_reply(connection,
                                                    xcb_intern_atom(connection, 0, (uint16_t) format.mimeType.size(), format.mimeType.data()),
                                                    nullptr);

                if (reply != nullptr && reply->atom != XCB_ATOM_NONE && extraFormats.size() < maxExtraFormats)
                    extraFormats.push_back({ reply->atom, format.data });

                std::free(reply);
            }

            requestedExtraFormats.clear();

            xcb_set_selection_owner(connection, window, atoms.selection, XCB_CURRENT_TIME);

            phase = Phase::dragging;
            target = XCB_NONE;
            awaitingStatus = targetAccepts = false;
            sentX = sentY = noPosition;
        }
    }

    void dispatchPendingEvents()
    {
        while (auto* event = xcb_poll_for_event(connection))
        {
            switch (event->response_type & 0x7f)
            {
                case XCB_SELECTION_REQUEST: handleSelectionRequest(*reinterpret_cast<xcb_selection_request_event_t*>(event)); break;
                case XCB_CLIENT_MESSAGE:    handleClientMessage(*reinterpret_cast<xcb_client_message_event_t*>(event)); break;
                default: break;
            }

            std::free(event);
        }
    }

    //==========================================================================
    // Drag state machine

    void updateDrag()
    {
        const auto now = Clock::now();

        if (phase == Phase::waitingForFinished)
        {
            if (now >= deadline)
                finishDrag();   // the target never said it was done; stop waiting for it

            return;
        }

        if (phase == Phase::dragging)
        {
            auto* pointer = xcb_query_pointer_reply(connection, xcb_query_pointer(connection, root), nullptr);

            if (pointer == nullptr)
            {
                sendLeave();
                finishDrag();
                return;
            }

            pointerX = pointer->root_x;
            pointerY = pointer->root_y;
            const bool buttonDown = (pointer->mask & anyMouseButton) != 0;
            const auto topLevelUnderPointer = pointer->child;
            std::free(pointer);

            updateTarget(topLevelUnderPointer);

            if (! buttonDown)
            {
                if (target == XCB_NONE)
                {
                    finishDrag();   // released over a window that doesn't take drops
                    return;
                }

                phase = Phase::releasing;
                deadline = now + statusTimeout;
            }
        }

        // Keep the target informed of where the pointer is (or where it was released).
        // XDND allows only one unanswered XdndPosition at a time.
        if (target != XCB_NONE && ! awaitingStatus && (pointerX != sentX || pointerY != sentY))
            sendPosition();

        if (phase == Phase::releasing)
        {
            const bool targetHasAnswered = ! awaitingStatus && pointerX == sentX && pointerY == sentY;

            if (targetHasAnswered || now >= deadline)
            {
                if (targetAccepts)
                {
                    sendClientMessage(atoms.drop, 0, XCB_CURRENT_TIME, 0, 0);
                    phase = Phase::waitingForFinished;
                    deadline = now + finishedTimeout;
                }
                else
                {
                    sendLeave();
                    finishDrag();
                }
            }
        }
    }

    // Finds the window that should receive the drag: the outermost XdndAware
    // window under the pointer, starting from the given child of the root.
    void updateTarget(xcb_window_t windowUnderPointer)
    {
        xcb_window_t newTarget = XCB_NONE;
        uint32_t newVersion = 0;

        for (int depth = 0; windowUnderPointer != XCB_NONE && depth < 32; ++depth)
        {
            auto* aware = xcb_get_property_reply(connection,
                                                 xcb_get_property(connection, 0, windowUnderPointer, atoms.aware,
                                                                  XCB_GET_PROPERTY_TYPE_ANY, 0, 1),
                                                 nullptr);

            const bool isAware = aware != nullptr && aware->type != XCB_ATOM_NONE && aware->format == 32
                              && xcb_get_property_value_length(aware) >= 4;

            if (isAware)
                newVersion = *static_cast<const uint32_t*>(xcb_get_property_value(aware));

            std::free(aware);

            if (isAware)
            {
                newTarget = windowUnderPointer;
                break;
            }

            auto* pointer = xcb_query_pointer_reply(connection, xcb_query_pointer(connection, windowUnderPointer), nullptr);
            windowUnderPointer = pointer != nullptr ? pointer->child : (xcb_window_t) XCB_NONE;
            std::free(pointer);
        }

        if (newTarget == target)
            return;

        sendLeave();

        target = newTarget;
        targetVersion = newVersion < xdndVersion ? newVersion : xdndVersion;
        awaitingStatus = targetAccepts = false;
        sentX = sentY = noPosition;

        if (target != XCB_NONE)
            sendClientMessage(atoms.enter, targetVersion << 24, atoms.uriList,
                              extraFormats.size() > 0 ? extraFormats[0].type : (xcb_atom_t) XCB_ATOM_NONE,
                              extraFormats.size() > 1 ? extraFormats[1].type : (xcb_atom_t) XCB_ATOM_NONE);
    }

    void finishDrag()
    {
        phase = Phase::idle;
        target = XCB_NONE;

        auto callback = std::move(onFinished);
        onFinished = nullptr;
        dragActive = false;

        if (callback)
            callback();
    }

    //==========================================================================
    // Messages to and from the drop target

    void sendClientMessage(xcb_atom_t type, uint32_t d1, uint32_t d2, uint32_t d3, uint32_t d4)
    {
        xcb_client_message_event_t message {};
        message.response_type = XCB_CLIENT_MESSAGE;
        message.format = 32;
        message.window = target;
        message.type = type;
        message.data.data32[0] = window;
        message.data.data32[1] = d1;
        message.data.data32[2] = d2;
        message.data.data32[3] = d3;
        message.data.data32[4] = d4;

        xcb_send_event(connection, 0, target, XCB_EVENT_MASK_NO_EVENT, reinterpret_cast<const char*>(&message));
    }

    void sendPosition()
    {
        const auto packed = ((uint32_t) pointerX << 16) | ((uint32_t) pointerY & 0xffff);
        sendClientMessage(atoms.position, 0, packed, XCB_CURRENT_TIME, atoms.actionCopy);

        sentX = pointerX;
        sentY = pointerY;
        awaitingStatus = true;
    }

    void sendLeave()
    {
        if (target != XCB_NONE)
            sendClientMessage(atoms.leave, 0, 0, 0, 0);
    }

    void handleClientMessage(const xcb_client_message_event_t& message)
    {
        if (message.format != 32 || message.data.data32[0] != target || target == XCB_NONE)
            return;

        if (message.type == atoms.status && (phase == Phase::dragging || phase == Phase::releasing))
        {
            awaitingStatus = false;
            targetAccepts = (message.data.data32[1] & 1) != 0;
        }
        else if (message.type == atoms.finished && phase == Phase::waitingForFinished)
        {
            finishDrag();
        }
    }

    //==========================================================================
    // Handing over the dragged file list or the clipboard text

    void handleSelectionRequest(const xcb_selection_request_event_t& request)
    {
        // Very old clients don't name a property; ICCCM says to use the target atom.
        const auto property = request.property != XCB_ATOM_NONE ? request.property : request.target;

        const bool isDrag = request.selection == atoms.selection;
        const bool isClipboard = request.selection == atoms.clipboard || request.selection == XCB_ATOM_PRIMARY;
        bool served = false;

        if (request.target == atoms.targets && (isDrag || isClipboard))
        {
            std::vector<xcb_atom_t> types { atoms.targets };

            if (isDrag)
            {
                types.push_back(atoms.uriList);

                for (const auto& format : extraFormats)
                    types.push_back(format.type);
            }
            else
            {
                types.insert(types.end(), { atoms.utf8String, atoms.textPlainUtf8, atoms.textPlain, atoms.text, XCB_ATOM_STRING });
            }

            xcb_change_property(connection, XCB_PROP_MODE_REPLACE, request.requestor, property, XCB_ATOM_ATOM, 32,
                                (uint32_t) types.size(), types.data());
            served = true;
        }
        else if (isDrag && request.target == atoms.uriList)
        {
            xcb_change_property(connection, XCB_PROP_MODE_REPLACE, request.requestor, property, atoms.uriList, 8,
                                (uint32_t) uriList.size(), uriList.data());
            served = true;
        }
        else if (isDrag)
        {
            for (const auto& format : extraFormats)
            {
                if (request.target == format.type)
                {
                    xcb_change_property(connection, XCB_PROP_MODE_REPLACE, request.requestor, property, format.type, 8,
                                        (uint32_t) format.data.size(), format.data.data());
                    served = true;
                    break;
                }
            }
        }
        else if (isClipboard && (request.target == atoms.utf8String || request.target == atoms.textPlainUtf8
                                 || request.target == atoms.textPlain || request.target == atoms.text
                                 || request.target == XCB_ATOM_STRING))
        {
            const auto type = request.target == atoms.text ? atoms.utf8String : request.target;
            xcb_change_property(connection, XCB_PROP_MODE_REPLACE, request.requestor, property, type, 8,
                                (uint32_t) clipboardText.size(), clipboardText.data());
            served = true;
        }

        xcb_selection_notify_event_t notify {};
        notify.response_type = XCB_SELECTION_NOTIFY;
        notify.time = request.time;
        notify.requestor = request.requestor;
        notify.selection = request.selection;
        notify.target = request.target;
        notify.property = served ? property : (xcb_atom_t) XCB_ATOM_NONE;

        xcb_send_event(connection, 0, request.requestor, XCB_EVENT_MASK_NO_EVENT, reinterpret_cast<const char*>(&notify));
        xcb_flush(connection);
    }
};

//==============================================================================
LinuxFileDragSource::LinuxFileDragSource()
    : impl(std::make_unique<Impl>())
{
    if (impl->open())
    {
        impl->usable = true;
        impl->thread = std::thread([this] { impl->run(); });
    }
}

LinuxFileDragSource::~LinuxFileDragSource()
{
    if (impl->thread.joinable())
    {
        impl->shouldExit = true;
        impl->wake();
        impl->thread.join();
    }

    impl->close();
}

bool LinuxFileDragSource::isAvailable() const noexcept
{
    return impl->usable.load();
}

bool LinuxFileDragSource::startDrag(const std::string& absolutePath, std::vector<ExtraFormat> extraFormats,
                                    std::function<void()> onFinished)
{
    if (! isAvailable() || impl->dragActive.exchange(true))
        return false;

    {
        const std::lock_guard<std::mutex> lock(impl->requestLock);
        impl->requestedUriList = makeFileUri(absolutePath) + "\r\n";
        impl->requestedExtraFormats = std::move(extraFormats);
        impl->requestedOnFinished = std::move(onFinished);
        impl->dragRequested = true;
    }

    impl->wake();
    return true;
}

void LinuxFileDragSource::setClipboardText(const std::string& utf8Text)
{
    if (! isAvailable())
        return;

    {
        const std::lock_guard<std::mutex> lock(impl->requestLock);
        impl->requestedClipboardText = utf8Text;
        impl->clipboardRequested = true;
    }

    impl->wake();
}

#endif
